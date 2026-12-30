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
//! [`ThreadedAirtime`] runs on a thread of its own, with a runtime of its own, as the flows and the
//! metrics.

// Production code reads untrusted bytes with checked access; a test's out-of-range index is its
// failure report.
#![cfg_attr(not(test), warn(clippy::indexing_slicing))]

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::net::Shutdown;
use std::ops::ControlFlow;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::identity::{MacAddress, NodeId};
use skein_common::regulatory::Band;
use thiserror::Error;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::warn;

use self::account::{Mismatch, Seconds};
use self::debugfs::{InstalledKeys, KeysError};
use self::frame::{Category, DataFrame, Frame, Kind, NoDataHeader, ShortFrame};
use self::keys::{Decided, InstalledKey, KeyRing, KeysRequest, Opening, Unopened};
use self::phy::{BasicRates, UnknownBasicRate};
use self::record::{MAX_RECORD, RecordError, Transmission};
use self::rows::{Rows, write_seconds};
use super::clock::ticks;
use super::plan::Radio;
use super::ports::Entrances;
use super::recorder::{ByKind, Counted, RecorderError, Threaded, ThreadedRecorder, WorkError};
use crate::fs::remove_if_there;
use crate::output::RunDir;

pub(crate) mod account;
pub(crate) mod ccmp;
pub(crate) mod debugfs;
pub(crate) mod frame;
pub(crate) mod keys;
pub(crate) mod payload;
pub(crate) mod phy;
pub(crate) mod record;
#[cfg(test)]
mod recorded;
mod rows;

pub(crate) use rows::{read_airtime, read_channel};
#[cfg(test)]
pub(in crate::testbed) mod testing;

/// Where simhost's wmediumd sends its frame records (`-f`, `nix/modules/simhost.nix`).
pub(crate) const WMEDIUMD_FRAMES: &str = "/run/wmediumd/frames.sock";
/// How often the ready seconds are written.
const PERIOD: Duration = Duration::from_secs(1);
/// How often problems are logged, by kind, in periods.
const PROBLEMS_LOGGED_EVERY: u32 = 60;
/// A buffer a byte longer than the longest record: a longer datagram, which `recv` cuts to the
/// buffer, is refused for its length.
const DATAGRAM: usize = MAX_RECORD + 1;

/// Each node's basic rates on each band: those its ACKs go at.
pub(crate) type BasicRatesOf = BTreeMap<(NodeId, Band), BasicRates>;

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

/// Each node's basic rates on each band, from their values (Mb/s) in `rates`.
///
/// # Errors
/// [`AirtimeError::BasicRate`] for a basic rate that is no 802.11 legacy rate.
pub(crate) fn basic_rates<'r>(
    rates: impl IntoIterator<Item = (NodeId, Band, &'r [u64])>,
) -> Result<BasicRatesOf, AirtimeError> {
    let basic = rates
        .into_iter()
        .map(|(node, band, mbps)| Ok(((node, band), BasicRates::of_mbps(mbps.iter().copied())?)))
        .collect::<Result<_, UnknownBasicRate>>()?;
    Ok(basic)
}

impl<K: InstalledKeys + Clone + Send + Sync + 'static> ThreadedAirtime<K> {
    /// The airtime of wmediumd's records at `socket`, into `dir`, with each node's `basic` rates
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
        let basic = self.basic.clone();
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
                            zero,
                        };
                        watch(&socket, &basic, &keys, &rows, clock, stop).await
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
        reason = "wmediumd dates its records on CLOCK_MONOTONIC, which tokio's clock does not read; the \
                  recorder, a shell, reads it once at the run's t = 0 to put them on the run's time (ADR-175)"
    )]
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let seconds = u64::try_from(now.tv_sec).unwrap_or(0);
    let nanos = u32::try_from(now.tv_nsec).unwrap_or(0);
    Duration::new(seconds, nanos)
}

/// The run's t = 0 on tokio's clock and on `CLOCK_MONOTONIC`.
#[derive(Debug, Clone, Copy)]
struct Clock {
    start: Instant,
    zero: Duration,
}

impl Clock {
    /// The run's time now, on tokio's clock.
    fn now(self) -> Duration {
        Instant::now().saturating_duration_since(self.start)
    }
}

/// Accounts the records `socket` receives until `stop` is cancelled, then those queued at it,
/// with the radios' keys read from `keys`, writing each second's rows to `rows` once ready.
async fn watch<K: InstalledKeys>(
    socket: &tokio::net::UnixDatagram,
    basic: &BasicRatesOf,
    keys: &K,
    rows: &Rows,
    clock: Clock,
    stop: CancellationToken,
) -> Result<(), RecorderError<AirtimeError>> {
    let mut seconds = Seconds::new(clock.zero);
    let mut problems = Problems::new(PROBLEMS_LOGGED_EVERY);
    let mut ring = KeyRing::default();
    let mut buffer = vec![0; DATAGRAM];
    let first = clock.start.checked_add(PERIOD).unwrap_or(clock.start);
    let mut ticks = ticks(first, PERIOD);
    let stopped = loop {
        tokio::select! {
            // The tick before the socket: under a flood the socket always has a record, and a
            // second is still written 2 s after it ends (ADR-112 item 6).
            biased;
            () = stop.cancelled() => break Instant::now(),
            now = ticks.tick() => {
                let ready = seconds.ready(now.saturating_duration_since(clock.start));
                write_seconds(rows, &ready).await?;
                problems.tick();
            }
            received = socket.recv(&mut buffer) => {
                let length = received.map_err(AirtimeError::Receive)?;
                let datagram = buffer.get(..length).unwrap_or_default();
                let mut accounts = Accounts { basic, ring: &mut ring, seconds: &mut seconds, problems: &mut problems };
                account_record(&mut accounts, keys, datagram, clock.now()).await;
            }
        }
    };
    // The records queued at the stop, however fast wmediumd sends (#352). Shut for reading, the
    // socket refuses its next ones (`EPIPE`, decided under the lock that queues them in
    // `unix_dgram_sendmsg`), so the queue only shrinks. A socket that cannot be shut fails the
    // run as a receive error does, without the stop's seconds: their `missed` would leave out the
    // records still queued.
    socket
        .shutdown(Shutdown::Read)
        .map_err(AirtimeError::Shutdown)?;
    // Shut, it stays readable to tokio (`READ_CLOSED` is never cleared): the `WouldBlock` that
    // ends the drain is the kernel's empty queue, not a readiness tokio has not seen yet. `recv`
    // could wait forever (tokio#1679).
    socket.readable().await.map_err(AirtimeError::Receive)?;
    let mut accounts = Accounts {
        basic,
        ring: &mut ring,
        seconds: &mut seconds,
        problems: &mut problems,
    };
    loop {
        let length = match socket.try_recv(&mut buffer) {
            Ok(length) => length,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => return Err(AirtimeError::Receive(e).into()),
        };
        let datagram = buffer.get(..length).unwrap_or_default();
        account_record(&mut accounts, keys, datagram, clock.now()).await;
    }
    // The problems left are logged as `problems` goes.
    let rest = seconds.rest(stopped.saturating_duration_since(clock.start));
    write_seconds(rows, &rest).await?;
    Ok(())
}

/// Accounts `datagram`, received at `now` (run time), reading a radio's keys from `keys` first
/// when the ring asks for them, before the next record comes.
async fn account_record<K: InstalledKeys>(
    accounts: &mut Accounts<'_>,
    keys: &K,
    datagram: &[u8],
    now: Duration,
) {
    if let Accounting::Read(pending) = accounts.account(datagram, now) {
        let read = keys.keys(pending.radio()).await;
        accounts.answer(pending, read, now);
    }
}

/// What a record is counted with: each node's basic rates, the radios' keys, the seconds and the
/// problems.
struct Accounts<'a> {
    basic: &'a BasicRatesOf,
    ring: &'a mut KeyRing,
    seconds: &'a mut Seconds,
    problems: &'a mut Problems,
}

/// What became of a record.
#[derive(Debug)]
#[must_use = "a record whose keys are to be read is not counted yet"]
enum Accounting<'d> {
    /// Its frame is counted, or its problem.
    Counted,
    /// Nothing yet: its data frame needs its transmitter's keys read first, and
    /// [`Accounts::answer`] counts it with the read.
    Read(Pending<'d>),
}

/// A record whose data frame waits for the read of its transmitter's keys the ring asked for.
#[derive(Debug)]
#[must_use = "the record is counted only by the read's answer"]
struct Pending<'d> {
    transmission: Transmission<'d>,
    frame: Frame<'d>,
    /// The data frame's receiver.
    receiver: MacAddress,
    request: KeysRequest<'d>,
}

impl Pending<'_> {
    /// The radio whose keys are read.
    const fn radio(&self) -> Radio {
        self.request.radio()
    }
}

impl Accounts<'_> {
    /// Counts the frame of `datagram`, received at `now` (run time), or its problem; or, for a data
    /// frame whose transmitter's keys are read first, nothing yet.
    fn account<'d>(&mut self, datagram: &'d [u8], now: Duration) -> Accounting<'d> {
        let transmission = match Transmission::parse(datagram) {
            Ok(transmission) => transmission,
            Err(e) => {
                self.problems.add(Problem::Record(e));
                return Accounting::Counted;
            }
        };
        let frame = match frame::classify(transmission.prefix()) {
            Ok(frame) => frame,
            Err(e) => {
                // The frame, and the records lost before it, as for a late frame.
                self.seconds.miss(&transmission);
                self.problems.add(Problem::Frame(e));
                return Accounting::Counted;
            }
        };
        let category = match frame.kind {
            Kind::Known(category) => category,
            Kind::Data(data) => match self.data(&data, now) {
                ControlFlow::Continue(category) => category,
                ControlFlow::Break(request) => {
                    return Accounting::Read(Pending {
                        transmission,
                        frame,
                        receiver: data.receiver,
                        request,
                    });
                }
            },
            Kind::Unreadable(e) => {
                self.problems.add(Problem::Data(e));
                Category::Undecrypted
            }
        };
        self.count(&transmission, frame, category);
        Accounting::Counted
    }

    /// Counts the record of `pending`, its data frame decided at `now` with `read`, the read its
    /// ring asked for: undecrypted, with the read's error, if the read failed.
    fn answer(
        &mut self,
        pending: Pending<'_>,
        read: Result<Vec<InstalledKey>, KeysError>,
        now: Duration,
    ) {
        let Pending {
            transmission,
            frame,
            receiver,
            request,
        } = pending;
        let decided = self.ring.answer(request, read, now);
        let category = self.decided(decided, receiver);
        self.count(&transmission, frame, category);
    }

    /// The category of the data frame `data`, decided at `now` from its transmitter's keys as last
    /// read; or the ring's request to read them first.
    fn data<'d>(
        &mut self,
        data: &DataFrame<'d>,
        now: Duration,
    ) -> ControlFlow<KeysRequest<'d>, Category> {
        match self.ring.open(data, now) {
            Opening::Decided(decided) => {
                ControlFlow::Continue(self.decided(Ok(decided), data.receiver))
            }
            Opening::Read(request) => ControlFlow::Break(request),
        }
    }

    /// The category of a data frame to `receiver`, `decided`, or whose keys could not be read:
    /// undecrypted, with its problem, if it stays closed.
    fn decided(&mut self, decided: Result<Decided, KeysError>, receiver: MacAddress) -> Category {
        let undecrypted = match decided {
            Ok(Decided::Opened(opened)) => return payload::category(opened, receiver),
            Ok(Decided::Closed(e)) => Undecrypted::Unopened(e),
            Err(e) => Undecrypted::Unread(e),
        };
        self.problems.add(Problem::Undecrypted(undecrypted));
        Category::Undecrypted
    }

    /// Counts `transmission`'s frame, of `category`.
    fn count(&mut self, transmission: &Transmission<'_>, frame: Frame<'_>, category: Category) {
        let node = transmission.transmitter().decode().map(|(node, _)| node);
        // A node unknown here: the mandatory rates alone.
        let mandatory = BasicRates::default();
        let rates = node
            .and_then(|node| self.basic.get(&(node, transmission.band())))
            .unwrap_or(&mandatory);
        let airtime = account::airtime(transmission, frame, rates);
        if let Some(mismatch) = airtime.mismatch {
            self.problems.add(Problem::Txtime(mismatch));
        }
        self.seconds.add(transmission, node, category, airtime);
    }
}

/// A protected data frame that stays closed.
#[derive(Debug, Error)]
enum Undecrypted {
    /// No key of its transmitter opens it.
    #[error(transparent)]
    Unopened(Unopened),
    /// Its transmitter's keys cannot be read.
    #[error("reading the keys")]
    Unread(#[source] KeysError),
}

impl Undecrypted {
    /// A stable label for logs.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Unopened(e) => e.kind(),
            Self::Unread(e) => e.kind(),
        }
    }
}

/// Something about a record that is not as it should be.
#[derive(Debug, Error)]
enum Problem {
    /// A datagram that is no frame record.
    #[error("a frame record")]
    Record(#[source] RecordError),
    /// A frame without its header.
    #[error("a frame")]
    Frame(#[source] ShortFrame),
    /// A TXTIME that is not wmediumd's.
    #[error("a TXTIME")]
    Txtime(#[source] Mismatch),
    /// A data frame without its headers.
    #[error("a data frame")]
    Data(#[source] NoDataHeader),
    /// A protected data frame that stays closed.
    #[error("a protected data frame")]
    Undecrypted(#[source] Undecrypted),
}

impl Counted for Problem {
    const LOGGED_AS: &'static str = "airtime records with problems";

    fn kind(&self) -> &'static str {
        match self {
            Self::Record(e) => e.kind(),
            Self::Frame(_) => "frame-short",
            Self::Txtime(_) => "txtime-mismatch",
            Self::Data(e) => e.kind(),
            Self::Undecrypted(e) => e.kind(),
        }
    }
}

/// The records' problems by kind, logged every [`PROBLEMS_LOGGED_EVERY`] periods.
type Problems = ByKind<Problem>;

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
