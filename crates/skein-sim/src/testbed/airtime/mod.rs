// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's airtime (08 §2.6, ADR-112, ADR-113): the time each frame keeps its band's medium, by
//! its transmitter and its kind, each second, into the run's `metrics/`: `airtime.csv` and
//! `channel.csv`.
//!
//! wmediumd sends a record of each frame it queues to a Unix datagram socket ([`WMEDIUMD_FRAMES`],
//! its `-f`): when the frame starts on the medium, every rate it was tried at with its tries,
//! whether it was acknowledged, and its first bytes ([`record`]). skein-sim binds the socket at the
//! run's t = 0, and for each record:
//! - tells the frame's kind from its 802.11 header ([`frame`]), and a data frame's from what it
//!   carries ([`payload`]): decrypted with its transmitter's keys ([`keys`], [`ccmp`]), batman-adv's
//!   packet and the frame inside; when the keys must be read first, it reads them from debugfs
//!   ([`debugfs`]), and the read decides the frame, before the next record;
//! - computes its airtime from its rates, 802.11's TXTIME, and checks each against wmediumd's
//!   ([`phy`], [`mod@account`]);
//! - counts it in the second it starts in, under its band, its transmitter's node and its kind.
//!
//! A second is written two seconds after it ends; when the run stops, what came before is, up to
//! the second two seconds after the stop falls in, and a frame dated later counts as missed.
//! wmediumd never waits for skein-sim: a record it could not send is lost, and the next one of the
//! band says how many, `missed` in `channel.csv`. wmediumd counts them by frequency, 2.4 GHz or
//! other, so they are missed on their frequency's band, not on their radio's. At the stop the
//! socket is shut for reading: the records queued then are the run's last, and wmediumd's later
//! ones are refused (`EPIPE`) and not counted as missed, as they come after the stop (#352).
//! Records lost just before the stop are not counted: no later record of the run tells of them,
//! and wmediumd forgets them once it finds no reader, so no later reader is told either (#362). A
//! record that is no frame's, a TXTIME that is not wmediumd's, or a data frame that cannot be
//! read, is counted by kind and logged once a minute.
//!
//! What a record counts as is decided by a pure core, [`AirtimeCore`] (ADR-175), which reads no
//! clock, socket or file, and logs nothing; the loop here owns the socket, the clock, the keys' port
//! and the rows' writer, hands the core each record and the keys it asks for, writes the seconds
//! and logs the problems it hands out, and at the stop logs its status: the records received and
//! why a radio's keys were read again or not, by reason. [`ThreadedAirtime`] runs the loop on a
//! thread of its own, with a runtime of its own, as the flows and the metrics.

// Production code reads untrusted bytes with checked access; a test's out-of-range index is its
// failure report.
#![cfg_attr(not(test), warn(clippy::indexing_slicing))]

use std::fs;
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::regulatory::Band;
use thiserror::Error;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use self::counter::{AirtimeCore, Recorded, Stopped, Tick};
use self::debugfs::InstalledKeys;
use self::phy::{BasicRates, UnknownBasicRate};
use self::record::MAX_RECORD;
use self::rows::{Rows, write_seconds};
use super::clock::ticks;
use super::plan::Radio;
use super::ports::Entrances;
use super::recorder::{RecorderError, Threaded, ThreadedRecorder, WorkError};
use crate::fs::remove_if_there;
use crate::output::RunDir;

pub(crate) mod account;
pub(crate) mod ccmp;
pub(crate) mod counter;
pub(crate) mod debugfs;
pub(crate) mod frame;
pub(crate) mod keys;
pub(crate) mod payload;
pub(crate) mod phy;
pub(crate) mod record;
#[cfg(test)]
mod recorded;
mod rows;
pub(crate) mod units;

pub(crate) use self::counter::BasicRatesOf;
pub(crate) use rows::{read_airtime, read_channel};
#[cfg(test)]
pub(in crate::testbed) mod testing;

/// Where simhost's wmediumd sends its frame records (`-f`, `nix/modules/simhost.nix`).
pub(crate) const WMEDIUMD_FRAMES: &str = "/run/wmediumd/frames.sock";
/// How often the ready seconds are written.
const PERIOD: Duration = Duration::from_secs(1);
/// A buffer a byte longer than the longest record: a longer datagram, which `recv` cuts to the
/// buffer, is refused for its length.
const DATAGRAM: usize = MAX_RECORD + 1;

/// The run's airtime on a thread of its own, with a runtime of its own (ADR-112): wmediumd's
/// records received at `socket`, the rows written into the run's directory, the radios' keys
/// from `K`.
#[derive(Debug)]
pub(crate) struct ThreadedAirtime<K> {
    socket: PathBuf,
    dir: RunDir,
    basic: BasicRatesOf,
    keys: K,
}

/// Each node's basic rates on each band, its radio's, from their values (Mb/s) in `rates`.
///
/// # Errors
/// [`AirtimeError::BasicRate`] for a basic rate that is no 802.11 legacy rate.
pub(crate) fn basic_rates<'r>(
    rates: impl IntoIterator<Item = (NodeId, Band, &'r [u64])>,
) -> Result<BasicRatesOf, AirtimeError> {
    let basic = rates
        .into_iter()
        .map(|(node, band, mbps)| {
            Ok((
                Radio::new(node, band),
                BasicRates::of_mbps(mbps.iter().copied())?,
            ))
        })
        .collect::<Result<_, UnknownBasicRate>>()?;
    Ok(basic)
}

impl<K: InstalledKeys + Clone + Send + Sync + 'static> ThreadedAirtime<K> {
    /// The airtime of wmediumd's records at `socket`, into `dir`, with each radio's `basic` rates
    /// and the radios' `keys`.
    #[must_use]
    pub(crate) fn new(socket: &Path, dir: RunDir, basic: BasicRatesOf, keys: K) -> Self {
        Self {
            socket: socket.to_owned(),
            dir,
            basic,
            keys,
        }
    }
}

impl<K: InstalledKeys + Clone + Send + Sync + 'static> ThreadedRecorder for ThreadedAirtime<K> {
    type Error = AirtimeError;

    /// Binds the socket, makes the files and starts their thread; wmediumd's socket is simhost's,
    /// in no namespace of the testbed's.
    fn spawn(
        &self,
        start: Instant,
        _: &Entrances,
    ) -> Result<Threaded<AirtimeError>, RecorderError<AirtimeError>> {
        let socket = bind(&self.socket)?;
        let (rows, writer) = rows::start(&self.dir.metrics())?;
        // t = 0 on CLOCK_MONOTONIC, which wmediumd's times are on.
        let zero = monotonic().saturating_sub(start.elapsed());
        let core = AirtimeCore::new(self.basic.clone(), zero);
        let keys = self.keys.clone();
        let path = self.socket.clone();
        let start = start.into_std();
        Ok(Threaded::spawn_until(
            "airtime",
            writer,
            move |stop| async move {
                let received =
                    tokio::net::UnixDatagram::from_std(socket).map_err(AirtimeError::Receive);
                let watched = match received {
                    Ok(socket) => {
                        let clock = Clock {
                            start: Instant::from_std(start),
                        };
                        watch(&socket, core, &keys, &rows, clock, stop).await
                    }
                    Err(e) => Err(e.into()),
                };
                // A run ends with its socket; the next binds its own.
                if let Err(e) = fs::remove_file(&path) {
                    warn!(error = %e, path = %path.display(), "the frame records' socket stays");
                }
                watched
            },
        )?)
    }
}

/// `path`, bound for wmediumd's records: one an earlier run left is replaced.
fn bind(path: &Path) -> Result<UnixDatagram, AirtimeError> {
    let bound = |source| AirtimeError::Bind {
        path: path.to_owned(),
        source,
    };
    remove_if_there(path).map_err(bound)?;
    let socket = UnixDatagram::bind(path).map_err(bound)?;
    socket.set_nonblocking(true).map_err(bound)?;
    Ok(socket)
}

/// `CLOCK_MONOTONIC`, wmediumd's clock.
fn monotonic() -> Duration {
    #[expect(
        clippy::disallowed_methods,
        reason = "wmediumd dates its records on CLOCK_MONOTONIC, which tokio's clock does not read; this \
                  shell reads it once, when the recorder starts, to find the run's t = 0 on it (ADR-175)"
    )]
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let seconds = u64::try_from(now.tv_sec).unwrap_or(0);
    let nanos = u32::try_from(now.tv_nsec).unwrap_or(0);
    Duration::new(seconds, nanos)
}

/// The run's t = 0 on tokio's clock.
#[derive(Debug, Clone, Copy)]
struct Clock {
    start: Instant,
}

impl Clock {
    /// The run's time now, on tokio's clock.
    fn now(self) -> Duration {
        Instant::now().saturating_duration_since(self.start)
    }

    /// The run's time at `instant`.
    fn at(self, instant: Instant) -> Duration {
        instant.saturating_duration_since(self.start)
    }
}

/// Accounts the records `socket` receives with `core` until `stop` is cancelled, then those
/// queued at it, with the radios' keys read from `keys`, writing each second's rows to `rows` once
/// ready. The problems the core hands out are logged, and those it holds when the loop ends,
/// however it ends; at the stop, its status too.
async fn watch<K: InstalledKeys>(
    socket: &tokio::net::UnixDatagram,
    mut core: AirtimeCore,
    keys: &K,
    rows: &Rows,
    clock: Clock,
    stop: CancellationToken,
) -> Result<(), RecorderError<AirtimeError>> {
    let stopped = match receive(socket, &mut core, keys, rows, clock, stop).await {
        Ok(at) => at,
        Err(failed) => {
            // None of the stop's seconds: their `missed` would leave out the records still
            // queued, or their writer is gone.
            core.into_problems().log();
            return Err(failed);
        }
    };
    let Stopped {
        seconds,
        problems,
        status,
    } = core.stop(stopped);
    problems.log();
    info!(
        records = status.records,
        rereads = %status.rereads,
        "the airtime's records accounted"
    );
    write_seconds(rows, &seconds).await?;
    Ok(())
}

/// Hands `core` the records `socket` receives until `stop` is cancelled, then those queued at it,
/// and the reads of the radios' keys from `keys` it asks for; writes the seconds it hands out to
/// `rows` and logs its problems at each tick. When the run stopped, in its time.
async fn receive<K: InstalledKeys>(
    socket: &tokio::net::UnixDatagram,
    core: &mut AirtimeCore,
    keys: &K,
    rows: &Rows,
    clock: Clock,
    stop: CancellationToken,
) -> Result<Duration, RecorderError<AirtimeError>> {
    let mut buffer = vec![0; DATAGRAM];
    let first = clock.start.checked_add(PERIOD).unwrap_or(clock.start);
    let mut ticks = ticks(first, PERIOD);
    let stopped = loop {
        tokio::select! {
            // The tick before the socket: under a flood the socket always has a record, and a
            // second is still written 2 s after it ends (ADR-112 item 6).
            biased;
            () = stop.cancelled() => break clock.now(),
            now = ticks.tick() => {
                let Tick { seconds, problems } = core.tick(clock.at(now));
                // Logged before the write, which can fail: the core hands them out once.
                problems.log();
                write_seconds(rows, &seconds).await?;
            }
            received = socket.recv(&mut buffer) => {
                let length = received.map_err(AirtimeError::Receive)?;
                let datagram = buffer.get(..length).unwrap_or_default();
                count_record(core, keys, datagram, clock.now()).await;
            }
        }
    };
    // The records queued at the stop, however fast wmediumd sends (#352). Shut for reading, the
    // socket refuses its next ones (`EPIPE`, decided under the lock that queues them in
    // `unix_dgram_sendmsg`), so the queue only shrinks. A socket that cannot be shut fails the
    // run as a receive error does.
    socket
        .shutdown(Shutdown::Read)
        .map_err(AirtimeError::Shutdown)?;
    // Shut, it stays readable to tokio (`READ_CLOSED` is never cleared): the `WouldBlock` that
    // ends the drain is the kernel's empty queue, not a readiness tokio has not seen yet. `recv`
    // could wait forever (tokio#1679).
    socket.readable().await.map_err(AirtimeError::Receive)?;
    loop {
        let length = match socket.try_recv(&mut buffer) {
            Ok(length) => length,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => return Err(AirtimeError::Receive(e).into()),
        };
        let datagram = buffer.get(..length).unwrap_or_default();
        count_record(core, keys, datagram, clock.now()).await;
    }
    Ok(stopped)
}

/// Hands `core` `datagram`, received at `now` (run time), and first, when it asks for them, the
/// keys of a radio read from `keys`, before the next record comes.
async fn count_record<K: InstalledKeys>(
    core: &mut AirtimeCore,
    keys: &K,
    datagram: &[u8],
    now: Duration,
) {
    if let Recorded::Read(pending) = core.record(datagram, now) {
        let request = pending.request();
        let radio = request.radio();
        debug!(%radio, reason = %request.reason(), "reading a radio's keys");
        let read = keys.keys(radio).await;
        core.answer(pending, read, now);
    }
}

/// Why the run's airtime failed, beyond what every recorder shares ([`RecorderError`]).
#[derive(Debug, Error)]
pub enum AirtimeError {
    /// A node's basic rate is no 802.11 legacy rate.
    #[error("a basic rate")]
    BasicRate(#[from] UnknownBasicRate),
    /// The records' socket could not be bound.
    #[error("binding {}", path.display())]
    Bind {
        /// Its path.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The socket failed.
    #[error("receiving frame records")]
    Receive(#[source] io::Error),
    /// The socket could not be shut for reading at the stop.
    #[error("shutting the frame records' socket for reading")]
    Shutdown(#[source] io::Error),
}

impl WorkError for AirtimeError {
    fn kind(&self) -> &'static str {
        match self {
            Self::BasicRate(_) => "basic-rate-unknown",
            Self::Bind { .. } => "frames-bind",
            Self::Receive(_) => "frames-receive",
            Self::Shutdown(_) => "frames-shutdown",
        }
    }
}

#[cfg(test)]
mod tests;
