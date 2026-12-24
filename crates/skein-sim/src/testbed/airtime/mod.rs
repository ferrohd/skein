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
//!   packet and the frame inside;
//! - computes its airtime from its rates, 802.11's TXTIME, and checks each against wmediumd's
//!   ([`phy`], [`mod@account`]);
//! - counts it in the second it starts in, under its band, its transmitter's node and its kind.
//!
//! A second is written two seconds after it ends; when the run stops, what came before is.
//! wmediumd never waits for skein-sim: a record it could not send is lost, and the next one of the
//! band says how many, `missed` in `channel.csv`. A record that is no frame's, a TXTIME that is not
//! wmediumd's, or a data frame that cannot be read, is counted by kind and logged once a minute.
//!
//! [`ThreadedAirtime`] runs on a thread of its own, with a runtime of its own, as the flows and the
//! metrics.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::future::{self, Future};
use std::io;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::config::NodeId;
use skein_common::regulatory::Band;
use thiserror::Error;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::warn;

use self::account::{Mismatch, Seconds};
use self::frame::{Category, Kind, ShortFrame};
use self::keys::{InstalledKeys, KeyRing, Unopened};
use self::payload::{DataFrame, NoDataHeader};
use self::phy::{BasicRates, UnknownBasicRate};
use self::record::{RecordError, Transmission};
use self::rows::Rows;
use super::csv::{CsvError, WriterGone};
use super::events::PlayError;
use super::recorder::{Recorder, Stop, ThreadFailure, Threaded, WorkError};
use crate::output::RunDir;

pub mod account;
pub mod ccmp;
pub mod frame;
pub mod keys;
pub mod payload;
pub mod phy;
pub mod record;
#[cfg(test)]
mod recorded;
mod rows;
#[cfg(test)]
mod testing;

/// Where simhost's wmediumd sends its frame records (`-f`, `nix/modules/simhost.nix`).
pub const WMEDIUMD_FRAMES: &str = "/run/wmediumd/frames.sock";
/// How often the ready seconds are written.
const PERIOD: Duration = Duration::from_secs(1);
/// How often problems are logged, by kind, in periods.
const PROBLEMS_LOGGED_EVERY: u32 = 60;
/// A buffer above any record: 48 + 4 · 8 + 512 bytes (`frames.h`). A longer datagram is cut, and
/// refused.
const DATAGRAM: usize = 1024;

/// Each node's basic rates on each band: those its ACKs go at.
pub type BasicRatesOf = BTreeMap<(NodeId, Band), BasicRates>;

/// The run's airtime on a thread of its own, with a runtime of its own (ADR-112): wmediumd's
/// records received at `socket`, the rows written into the run's directory, the radios' keys
/// from `K`.
#[derive(Debug)]
pub struct ThreadedAirtime<K> {
    socket: PathBuf,
    dir: RunDir,
    basic: BasicRatesOf,
    keys: K,
}

/// Each node's basic rates on each band, from their values (Mb/s) in `rates`.
///
/// # Errors
/// [`AirtimeError::BasicRate`] for a basic rate that is no 802.11 legacy rate.
pub fn basic_rates<'r>(
    rates: impl IntoIterator<Item = (NodeId, Band, &'r [u64])>,
) -> Result<BasicRatesOf, AirtimeError> {
    let basic = rates
        .into_iter()
        .map(|(node, band, mbps)| Ok(((node, band), BasicRates::of_mbps(mbps.iter().copied())?)))
        .collect::<Result<_, UnknownBasicRate>>()?;
    Ok(basic)
}

impl<K: InstalledKeys + Clone + Send + 'static> ThreadedAirtime<K> {
    /// The airtime of wmediumd's records at `socket`, into `dir`, with each node's `basic` rates
    /// and the radios' `keys`.
    #[must_use]
    pub fn new(socket: &Path, dir: RunDir, basic: BasicRatesOf, keys: K) -> Self {
        Self {
            socket: socket.to_owned(),
            dir,
            basic,
            keys,
        }
    }

    /// Binds the socket, makes the files and starts their thread.
    fn spawn(&self, start: Instant) -> Result<Threaded<AirtimeError>, AirtimeError> {
        let socket = bind(&self.socket)?;
        let (rows, writer) = rows::start(&self.dir.metrics())?;
        // t = 0 on CLOCK_MONOTONIC, which wmediumd's times are on.
        let zero = monotonic().saturating_sub(start.elapsed());
        let basic = self.basic.clone();
        let ring = KeyRing::new(self.keys.clone());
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
                        watch(&socket, &basic, ring, &rows, clock, stop).await
                    }
                    Err(e) => Err(e),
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

impl<K: InstalledKeys + Clone + Send + 'static> Recorder for ThreadedAirtime<K> {
    type Recording = Threaded<AirtimeError>;

    fn start(
        &mut self,
        start: Instant,
    ) -> impl Future<Output = Result<Threaded<AirtimeError>, PlayError>> + Send {
        future::ready(self.spawn(start).map_err(PlayError::Airtime))
    }
}

/// `path`, bound for wmediumd's records: one an earlier run left is replaced.
fn bind(path: &Path) -> Result<UnixDatagram, AirtimeError> {
    let bound = |source| AirtimeError::Bind {
        path: path.to_owned(),
        source,
    };
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(bound(e)),
        Ok(()) | Err(_) => {}
    }
    let socket = UnixDatagram::bind(path).map_err(bound)?;
    socket.set_nonblocking(true).map_err(bound)?;
    Ok(socket)
}

/// `CLOCK_MONOTONIC`, wmediumd's clock.
fn monotonic() -> Duration {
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

/// Accounts the records `socket` receives until `stop`, then those it had, writing each second's
/// rows to `rows` once ready.
async fn watch<K: InstalledKeys>(
    socket: &tokio::net::UnixDatagram,
    basic: &BasicRatesOf,
    mut ring: KeyRing<K>,
    rows: &Rows,
    clock: Clock,
    stop: Stop,
) -> Result<(), AirtimeError> {
    let mut seconds = Seconds::new(clock.zero);
    let mut problems = Problems::default();
    let mut buffer = vec![0; DATAGRAM];
    let first = clock.start.checked_add(PERIOD).unwrap_or(clock.start);
    let mut ticks = tokio::time::interval_at(first, PERIOD);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tokio::pin!(stop);
    loop {
        tokio::select! {
            // The tick before the socket: under a flood the socket always has a record, and a
            // second is still written 2 s after it ends (ADR-112 item 6).
            biased;
            () = &mut stop => break,
            now = ticks.tick() => {
                let ready = seconds.ready(now.saturating_duration_since(clock.start));
                rows.write(&ready).await?;
                problems.tick();
            }
            received = socket.recv(&mut buffer) => {
                let length = received.map_err(AirtimeError::Receive)?;
                let datagram = buffer.get(..length).unwrap_or_default();
                let mut accounts = Accounts { basic, ring: &mut ring, seconds: &mut seconds, problems: &mut problems };
                accounts.account(datagram, Instant::now()).await;
            }
        }
    }
    // What came before the stop.
    while let Ok(length) = socket.try_recv(&mut buffer) {
        let datagram = buffer.get(..length).unwrap_or_default();
        let mut accounts = Accounts {
            basic,
            ring: &mut ring,
            seconds: &mut seconds,
            problems: &mut problems,
        };
        accounts.account(datagram, Instant::now()).await;
    }
    rows.write(&seconds.rest()).await?;
    problems.log();
    Ok(())
}

/// What a record is counted with: each node's basic rates, the radios' keys, the seconds and the
/// problems.
struct Accounts<'a, K> {
    basic: &'a BasicRatesOf,
    ring: &'a mut KeyRing<K>,
    seconds: &'a mut Seconds,
    problems: &'a mut Problems,
}

impl<K: InstalledKeys> Accounts<'_, K> {
    /// Counts the frame of `datagram`, received at `now`, or its problem.
    async fn account(&mut self, datagram: &[u8], now: Instant) {
        let transmission = match Transmission::parse(datagram) {
            Ok(transmission) => transmission,
            Err(e) => return self.problems.add(Problem::Record(e)),
        };
        let frame = match frame::classify(&transmission.prefix) {
            Ok(frame) => frame,
            Err(e) => {
                // The frame, and the records of its band lost before it, as for a late frame.
                let missed = u64::from(transmission.lost).saturating_add(1);
                self.seconds.missed(transmission.band, missed);
                return self.problems.add(Problem::Frame(e));
            }
        };
        let category = match frame.kind {
            Kind::Known(category) => category,
            Kind::Data => self.data(&transmission.prefix, now).await,
        };
        let node = transmission.transmitter.decode().map(|(node, _)| node);
        // A node unknown here: the mandatory rates alone.
        let mandatory = BasicRates::default();
        let rates = node
            .and_then(|node| self.basic.get(&(node, transmission.band)))
            .unwrap_or(&mandatory);
        let airtime = account::airtime(&transmission, frame, rates);
        if let Some(mismatch) = airtime.mismatch {
            self.problems.add(Problem::Txtime(mismatch));
        }
        self.seconds.add(&transmission, node, category, airtime);
    }

    /// The category of the data frame whose first bytes are `prefix`: undecrypted, with its
    /// problem, if its body cannot be read.
    async fn data(&mut self, prefix: &[u8], now: Instant) -> Category {
        let opened = match DataFrame::parse(prefix) {
            Ok(frame) => match self.ring.open(&frame, now).await {
                Ok(opened) => Ok(payload::category(opened, frame.receiver)),
                Err(e) => Err(Problem::Unopened(e)),
            },
            Err(e) => Err(Problem::Data(e)),
        };
        opened.unwrap_or_else(|problem| {
            self.problems.add(problem);
            Category::Undecrypted
        })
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
    /// A protected data frame no key opens.
    #[error("a protected data frame")]
    Unopened(#[source] Unopened),
}

impl Problem {
    const fn kind(&self) -> &'static str {
        match self {
            Self::Record(e) => e.kind(),
            Self::Frame(_) => "frame-short",
            Self::Txtime(_) => "txtime-mismatch",
            Self::Data(e) => e.kind(),
            Self::Unopened(e) => e.kind(),
        }
    }
}

/// Problems by kind since they were last logged, each with its count and its last one.
#[derive(Debug, Default)]
struct Problems {
    by_kind: BTreeMap<&'static str, (u64, Problem)>,
    periods: u32,
}

impl Problems {
    fn add(&mut self, problem: Problem) {
        match self.by_kind.entry(problem.kind()) {
            Entry::Vacant(first) => {
                first.insert((1, problem));
            }
            Entry::Occupied(mut more) => {
                let (count, last) = more.get_mut();
                *count = count.saturating_add(1);
                *last = problem;
            }
        }
    }

    /// One more period: after [`PROBLEMS_LOGGED_EVERY`], the problems are logged.
    fn tick(&mut self) {
        self.periods = self.periods.saturating_add(1);
        if self.periods >= PROBLEMS_LOGGED_EVERY {
            self.log();
        }
    }

    fn log(&mut self) {
        for (kind, (count, last)) in std::mem::take(&mut self.by_kind) {
            let error: &(dyn std::error::Error + 'static) = &last;
            warn!(%kind, count, error, "airtime records with problems");
        }
        self.periods = 0;
    }
}

/// Why the run's airtime failed.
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
    /// The rows' writer stopped; its own error, once known, replaces this.
    #[error("the airtime's writer stopped")]
    WriterGone,
    /// The rows could not be written.
    #[error("writing the airtime")]
    Rows(#[source] CsvError),
    /// The airtime's thread failed.
    #[error("the airtime's thread")]
    Thread(#[source] ThreadFailure),
}

impl From<WriterGone> for AirtimeError {
    fn from(WriterGone: WriterGone) -> Self {
        Self::WriterGone
    }
}

impl From<CsvError> for AirtimeError {
    fn from(error: CsvError) -> Self {
        Self::Rows(error)
    }
}

impl From<ThreadFailure> for AirtimeError {
    fn from(failure: ThreadFailure) -> Self {
        match failure {
            ThreadFailure::Writer(e) => Self::Rows(e),
            failure @ (ThreadFailure::Spawn(_)
            | ThreadFailure::Runtime(_)
            | ThreadFailure::Task(_)) => Self::Thread(failure),
        }
    }
}

impl WorkError for AirtimeError {
    fn is_writer_gone(&self) -> bool {
        matches!(self, Self::WriterGone)
    }
}

impl AirtimeError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::BasicRate(_) => "basic-rate-unknown",
            Self::Bind { .. } => "frames-bind",
            Self::Receive(_) => "frames-receive",
            Self::WriterGone => "airtime-writer-gone",
            Self::Rows(e) => e.kind(),
            Self::Thread(e) => e.kind(),
        }
    }
}

#[cfg(test)]
mod tests;
