// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's flows on the testbed (ADR-110): generators and receivers in the EUDs' namespaces, in
//! skein-sim itself, which write what they measure (`rows`).
//!
//! Each flow runs in its window, from the run's t = 0, and its receiving end listens until the run
//! stops, so a datagram that arrives after the window still counts. Its sockets are made in its
//! EUDs' namespaces, bound to the EUDs' addresses (10.73.N.100, until DHCP in S3.11) and to ports
//! the kernel chooses; the sender learns the receiver's port in the process, so no port is set
//! aside for them. Every datagram carries its flow, its sequence number and its send time
//! (`packet`), and every namespace shares simhost's one clock: the receiver knows each
//! datagram's one-way delay exactly. Nothing marks the packets' DSCP: an EUD sends unmarked, as a
//! phone does, and its node classes what it forwards (S3.10).
//!
//! - **`probe`:** [`PROBE_SIZE`] datagrams every [`PROBE_INTERVAL`] (T3).
//! - **`bulk` over UDP:** datagrams of its size at its rate.
//! - **`bulk` over TCP:** as much as TCP takes, or no more than its cap, in chunks of
//!   [`PACED_CHUNK`] at the cap's rate. A connection that cannot open, or that closes, is tried
//!   again a second after ([`RETRY`]), each attempt given [`CONNECT_TIMEOUT`]; the receiver counts
//!   the bytes of each second.
//! - **Other kinds** are placeholders until their task: each logs when its window opens.
//!
//! [`ThreadedTraffic`] runs the flows on a thread of their own with a runtime of its own, so a busy
//! flow never delays the links' updates or the events; `play` is what runs there, and what the
//! tests run on a paused clock with the fake network.

use std::cell::Cell;
use std::convert::Infallible;
use std::fmt;
use std::future::{self, Future};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt as _;
use futures::future::try_join_all;
use futures::stream::FuturesUnordered;
use jiff::Timestamp;
use skein_common::config::NodeId;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::oneshot;
use tokio::time::{Instant, MissedTickBehavior, sleep_until, timeout};
use tracing::{debug, info};

use self::packet::Header;
use self::rows::{DatagramEvent, Row, Rows, StreamEvent, Writer, WriterGone};
use self::schedule::Schedule;
use super::plan::{Netns, eud_address};
use super::ports::{Datagram, Listener, PortError, Sockets};
use crate::output::{OutputError, RunDir};
use crate::scenario::{
    BulkLoad, Flow, FlowName, PROBE_INTERVAL, PROBE_SIZE, Rate, TlsSessions, Traffic as Kind,
    TrafficKind,
};

mod packet;
mod rows;
mod schedule;
mod sockets;

pub use rows::RowsError;
pub use sockets::{NetnsSockets, TcpListen, UdpDatagram};

/// How long a TCP connection may take to open before it is tried again.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
/// How long after a failed or closed connection the next is tried.
pub const RETRY: Duration = Duration::from_secs(1);
/// What a capped stream writes at a time: one segment's payload at an MTU of 1500 (1500 B less
/// 20 B of IPv4 and 32 B of TCP with timestamps).
pub const PACED_CHUNK: u16 = 1448;
/// What a greedy stream writes at a time.
const GREEDY_CHUNK: usize = 64 * 1024;
/// A received datagram's room: more than the largest a flow sends.
const DATAGRAM_ROOM: usize = 2048;
/// How often the flows' files are written out.
const FLUSH_PERIOD: Duration = Duration::from_secs(1);
/// The time over which a stream's receiver counts bytes.
const COUNT_PERIOD: Duration = Duration::from_secs(1);

/// A flow's index among the run's flows, from 0: its datagrams' headers name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct FlowIndex(u32);

impl FlowIndex {
    const fn get(self) -> u32 {
        self.0
    }
}

/// Where a flow's socket is: a namespace, and the address it binds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoint {
    netns: Netns,
    address: Ipv4Addr,
}

impl Endpoint {
    /// Node `node`'s EUD: its namespace, and its address ([`eud_address`]).
    #[must_use]
    pub const fn eud(node: NodeId) -> Self {
        Self {
            netns: Netns::Eud(node),
            address: eud_address(node),
        }
    }

    /// The namespace.
    #[must_use]
    pub const fn netns(self) -> Netns {
        self.netns
    }

    /// The address.
    #[must_use]
    pub const fn address(self) -> Ipv4Addr {
        self.address
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in {}", self.address, self.netns)
    }
}

/// What a flow's file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Measure {
    /// A row per datagram sent and received.
    Datagrams,
    /// Connections and the bytes of each second.
    Stream,
}

/// A flow of the run as the generators run it: its window from the run's t = 0, and its job.
#[derive(Debug, Clone)]
pub struct FlowPlan {
    index: FlowIndex,
    name: FlowName,
    start: Duration,
    end: Duration,
    job: Job,
}

/// What a flow's generator does.
#[derive(Debug, Clone, Copy)]
enum Job {
    /// Datagrams of `size` on `schedule`, from `from`'s EUD to `to`'s.
    Datagrams {
        from: NodeId,
        to: NodeId,
        schedule: Schedule,
        size: u16,
    },
    /// A TCP stream from `from`'s EUD to `to`'s, capped or not.
    Stream {
        from: NodeId,
        to: NodeId,
        cap: Option<Rate>,
    },
    /// Not generated yet: the task that adds it.
    Placeholder {
        kind: TrafficKind,
        until: &'static str,
    },
}

impl FlowPlan {
    /// The plans of `flows`, in a run of `duration`.
    #[must_use]
    pub fn of(flows: &[Flow], duration: Duration) -> Vec<Self> {
        (0..=u32::MAX)
            .zip(flows)
            .map(|(index, flow)| Self {
                index: FlowIndex(index),
                name: flow.name().clone(),
                start: flow.window().start(),
                end: flow.window().end(duration),
                job: Job::of(flow.traffic()),
            })
            .collect()
    }

    /// Its name.
    const fn name(&self) -> &FlowName {
        &self.name
    }

    /// What its file holds; `None` for a placeholder, which has none.
    const fn measure(&self) -> Option<Measure> {
        match self.job {
            Job::Datagrams { .. } => Some(Measure::Datagrams),
            Job::Stream { .. } => Some(Measure::Stream),
            Job::Placeholder { .. } => None,
        }
    }
}

impl Job {
    fn of(traffic: &Kind) -> Self {
        let placeholder = |until| Self::Placeholder {
            kind: traffic.kind(),
            until,
        };
        match *traffic {
            Kind::Probe(directed) => Self::Datagrams {
                from: directed.from_node(),
                to: directed.to_node(),
                schedule: Schedule::every(PROBE_INTERVAL),
                size: PROBE_SIZE.get(),
            },
            Kind::Bulk {
                directed,
                load: BulkLoad::Udp { rate, size },
            } => Self::Datagrams {
                from: directed.from_node(),
                to: directed.to_node(),
                schedule: Schedule::at_rate(rate, size.get()),
                size: size.get(),
            },
            Kind::Bulk {
                directed,
                load: BulkLoad::Tcp { cap },
            } => Self::Stream {
                from: directed.from_node(),
                to: directed.to_node(),
                cap,
            },
            Kind::Ptt { .. } | Kind::Cot { .. } | Kind::Geochat { .. } => placeholder("S2.10b"),
            Kind::TcpTls(TlsSessions::ToNode(_)) => placeholder("S2.10c"),
            Kind::TcpTls(TlsSessions::ToInternet { .. }) | Kind::Internet { .. } => {
                placeholder("S6.02")
            }
            Kind::VideoSource { .. } | Kind::VideoSubscribe { .. } => placeholder("A3"),
        }
    }
}

/// `start` plus `after`, or `None` beyond any instant.
fn at(start: Instant, after: Duration) -> Option<Instant> {
    start.checked_add(after)
}

/// Waits until `instant`, or for ever if there is none.
async fn sleep_until_or_never(instant: Option<Instant>) {
    match instant {
        Some(instant) => sleep_until(instant).await,
        None => future::pending().await,
    }
}

/// The time since the run's t = 0, `start`.
fn since(start: Instant) -> Duration {
    Instant::now().saturating_duration_since(start)
}

/// Plays `flows` from `start`, the run's t = 0, with sockets from `sockets`, handing their rows to
/// `rows` and having them written out each second. Returns only if a flow fails.
async fn play<S: Sockets>(
    flows: &[FlowPlan],
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> TrafficError {
    let each = try_join_all(flows.iter().map(|flow| run(flow, sockets, rows, start)));
    let flows = async {
        match each.await {
            Err(e) => e,
            // Only a run without flows gets here: nothing to do.
            Ok(_) => future::pending().await,
        }
    };
    let flush = async {
        let mut ticks =
            tokio::time::interval_at(at(start, FLUSH_PERIOD).unwrap_or(start), FLUSH_PERIOD);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            if let Err(gone) = rows.flush().await {
                return TrafficError::from(gone);
            }
        }
    };
    tokio::select! {
        e = flows => e,
        e = flush => e,
    }
}

/// Runs `flow` once its window opens; returns only if it fails.
async fn run<S: Sockets>(
    flow: &FlowPlan,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, TrafficError> {
    sleep_until_or_never(at(start, flow.start)).await;
    match flow.job {
        Job::Datagrams {
            from,
            to,
            schedule,
            size,
        } => {
            let ends = Ends { from, to };
            datagrams(flow, ends, schedule, size, sockets, rows, start).await
        }
        Job::Stream { from, to, cap } => {
            stream(flow, Ends { from, to }, cap, sockets, rows, start).await
        }
        Job::Placeholder { kind, until } => {
            info!(flow = %flow.name, %kind, %until, "traffic placeholder: not generated yet");
            future::pending().await
        }
    }
}

/// A flow's sending and receiving nodes.
#[derive(Debug, Clone, Copy)]
struct Ends {
    from: NodeId,
    to: NodeId,
}

/// A datagram flow: its receiver, then its sender, which sends in the window.
async fn datagrams<S: Sockets>(
    flow: &FlowPlan,
    ends: Ends,
    schedule: Schedule,
    size: u16,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, TrafficError> {
    let receiver = sockets
        .datagram(Endpoint::eud(ends.to))
        .await
        .map_err(TrafficError::Socket)?;
    let sender = sockets
        .datagram(Endpoint::eud(ends.from))
        .await
        .map_err(TrafficError::Socket)?;
    let target = SocketAddrV4::new(eud_address(ends.to), receiver.port());
    let receive = receive_datagrams(flow, ends, &receiver, rows, start);
    let send = async {
        send_datagrams(flow, ends, schedule, size, (&sender, target), rows, start).await?;
        future::pending::<Result<Infallible, TrafficError>>().await
    };
    tokio::try_join!(receive, send).map(|(never, _)| never)
}

/// Sends the flow's datagrams on `schedule` from the window's start until its end.
async fn send_datagrams<D: Datagram>(
    flow: &FlowPlan,
    ends: Ends,
    schedule: Schedule,
    size: u16,
    (socket, target): (&D, SocketAddrV4),
    rows: &Rows,
    start: Instant,
) -> Result<(), TrafficError> {
    let first = at(start, flow.start);
    let end = at(start, flow.end);
    let mut payload = vec![0; usize::from(size)];
    let (mut sent, mut late, mut refused) = (0_u64, 0_u64, 0_u64);
    for n in 0..=u32::MAX {
        let due = first
            .zip(schedule.due(n))
            .and_then(|(first, due)| first.checked_add(due));
        let Some(due) = due.filter(|&due| end.is_none_or(|end| due < end)) else {
            break;
        };
        sleep_until(due).await;
        if Instant::now().saturating_duration_since(due) > schedule.interval() {
            late = late.saturating_add(1);
        }
        let t = since(start);
        let seq = u64::from(n);
        Header {
            flow: flow.index,
            seq,
            sent: t,
        }
        .write(&mut payload);
        match socket.send_to(&payload, target).await {
            Ok(()) => {
                sent = sent.saturating_add(1);
                let row = Row::Datagram {
                    t,
                    event: DatagramEvent::Sent,
                    sender: ends.from,
                    receiver: ends.to,
                    seq,
                    bytes: size,
                    sent: None,
                };
                rows.send(flow.index, row).await?;
            }
            Err(error) => {
                refused = refused.saturating_add(1);
                debug!(flow = %flow.name, seq, %error, "datagram refused");
            }
        }
    }
    info!(flow = %flow.name, sent, late, refused, "the flow's window closed");
    Ok(())
}

/// Records every datagram of the flow that arrives, until the run stops.
async fn receive_datagrams<D: Datagram>(
    flow: &FlowPlan,
    ends: Ends,
    socket: &D,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, TrafficError> {
    let mut buffer = vec![0; DATAGRAM_ROOM];
    loop {
        let length = socket
            .recv(&mut buffer)
            .await
            .map_err(|source| TrafficError::Receive {
                flow: flow.name.clone(),
                source,
            })?;
        let t = since(start);
        let datagram = buffer.get(..length).unwrap_or_default();
        let Some(header) = Header::read(datagram).filter(|h| h.flow == flow.index) else {
            continue;
        };
        let row = Row::Datagram {
            t,
            event: DatagramEvent::Received,
            sender: ends.from,
            receiver: ends.to,
            seq: header.seq,
            bytes: u16::try_from(length).unwrap_or(u16::MAX),
            sent: Some(header.sent),
        };
        rows.send(flow.index, row).await?;
    }
}

/// A stream flow: its listener, the bytes it counts each second, and its sender.
async fn stream<S: Sockets>(
    flow: &FlowPlan,
    ends: Ends,
    cap: Option<Rate>,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, TrafficError> {
    let listener = sockets
        .listen(Endpoint::eud(ends.to))
        .await
        .map_err(TrafficError::Socket)?;
    let target = SocketAddrV4::new(eud_address(ends.to), listener.port());
    let received = Cell::new(0_u64);
    let accept = accept_all(flow, &listener, &received);
    let count = count_each_second(flow, ends, &received, rows, start);
    let send = async {
        send_stream(flow, ends, cap, sockets, target, rows, start).await?;
        future::pending::<Result<Infallible, TrafficError>>().await
    };
    tokio::try_join!(accept, count, send).map(|(never, _, _)| never)
}

/// Takes every connection to the flow's listener and counts what each brings, until the run stops.
async fn accept_all<L: Listener>(
    flow: &FlowPlan,
    listener: &L,
    received: &Cell<u64>,
) -> Result<Infallible, TrafficError>
where
    L::Stream: AsyncRead + Unpin,
{
    let mut readers = FuturesUnordered::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let stream = accepted.map_err(|source| TrafficError::Accept {
                    flow: flow.name.clone(),
                    source,
                })?;
                readers.push(read_all(stream, received));
            }
            Some(()) = readers.next() => {}
        }
    }
}

/// Counts what `stream` brings into `received` until it closes.
async fn read_all<R: AsyncRead + Unpin>(mut stream: R, received: &Cell<u64>) {
    let mut buffer = vec![0; GREEDY_CHUNK];
    while let Ok(length @ 1..) = stream.read(&mut buffer).await {
        let length = u64::try_from(length).unwrap_or(u64::MAX);
        received.set(received.get().saturating_add(length));
    }
}

/// Each second from the window's start, the bytes received in that second; after the window,
/// only seconds in which bytes still arrived.
async fn count_each_second(
    flow: &FlowPlan,
    ends: Ends,
    received: &Cell<u64>,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, TrafficError> {
    let Some(first) = at(start, flow.start.saturating_add(COUNT_PERIOD)) else {
        return future::pending().await;
    };
    let mut ticks = tokio::time::interval_at(first, COUNT_PERIOD);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let tick = ticks.tick().await;
        let t = tick.saturating_duration_since(start);
        let bytes = received.replace(0);
        if t > flow.end && bytes == 0 {
            continue;
        }
        let row = Row::Stream {
            t,
            event: StreamEvent::Received,
            sender: ends.from,
            receiver: ends.to,
            bytes: Some(bytes),
            reason: None,
        };
        rows.send(flow.index, row).await?;
    }
}

/// Connects and writes from the window's start until its end, connecting again [`RETRY`] after a
/// failure.
async fn send_stream<S: Sockets>(
    flow: &FlowPlan,
    ends: Ends,
    cap: Option<Rate>,
    sockets: &S,
    target: SocketAddrV4,
    rows: &Rows,
    start: Instant,
) -> Result<(), TrafficError> {
    let end = at(start, flow.end);
    let from = Endpoint::eud(ends.from);
    let row = |event, reason| Row::Stream {
        t: since(start),
        event,
        sender: ends.from,
        receiver: ends.to,
        bytes: None,
        reason,
    };
    loop {
        let tried = Instant::now();
        if end.is_some_and(|end| tried >= end) {
            return Ok(());
        }
        let connected = tokio::select! {
            connected = timeout(CONNECT_TIMEOUT, sockets.connect(from, target)) => connected,
            () = sleep_until_or_never(end) => return Ok(()),
        };
        let retry_from = match connected {
            Ok(Ok(mut stream)) => {
                rows.send(flow.index, row(StreamEvent::Connected, None))
                    .await?;
                let reason = tokio::select! {
                    error = write_until_failure(&mut stream, cap) => close_reason(&error),
                    () = sleep_until_or_never(end) => {
                        // The window closed: the connection ends cleanly.
                        drop(stream.shutdown().await);
                        "flow-ended"
                    }
                };
                rows.send(flow.index, row(StreamEvent::Closed, Some(reason)))
                    .await?;
                if reason == "flow-ended" {
                    return Ok(());
                }
                Instant::now()
            }
            Ok(Err(error)) => {
                debug!(flow = %flow.name, %error, "connection refused");
                tried
            }
            Err(_) => {
                debug!(flow = %flow.name, "connection timed out");
                tried
            }
        };
        sleep_until_or_never(at(retry_from, RETRY)).await;
    }
}

/// Writes into `stream` as fast as it takes, or at `cap`, until a write fails.
async fn write_until_failure<W: AsyncWrite + Unpin>(
    stream: &mut W,
    cap: Option<Rate>,
) -> io::Error {
    match cap {
        None => {
            let chunk = vec![0; GREEDY_CHUNK];
            loop {
                if let Err(error) = stream.write_all(&chunk).await {
                    return error;
                }
            }
        }
        Some(cap) => {
            let chunk = vec![0; usize::from(PACED_CHUNK)];
            let schedule = Schedule::at_rate(cap, PACED_CHUNK);
            let opened = Instant::now();
            for n in 0..=u32::MAX {
                let Some(due) = schedule.due(n).and_then(|due| opened.checked_add(due)) else {
                    break;
                };
                sleep_until(due).await;
                if let Err(error) = stream.write_all(&chunk).await {
                    return error;
                }
            }
            // A cap so low that no further chunk is due in any run: the connection idles.
            future::pending().await
        }
    }
}

/// A closed connection's reason, as its row gives it: a stable label.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "io::ErrorKind is std's and grows; any other kind is an io-error"
)]
fn close_reason(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::ConnectionReset => "reset",
        io::ErrorKind::ConnectionAborted => "aborted",
        io::ErrorKind::BrokenPipe => "broken-pipe",
        io::ErrorKind::TimedOut => "timed-out",
        io::ErrorKind::HostUnreachable => "host-unreachable",
        io::ErrorKind::NetworkUnreachable => "network-unreachable",
        io::ErrorKind::WriteZero => "closed-by-peer",
        _ => "io-error",
    }
}

/// The run's traffic, which a run starts at its t = 0 and stops before its testbed is removed.
pub trait Traffic {
    /// The traffic once started.
    type Running: Running + Send;

    /// Starts the flows from `start`, the run's t = 0.
    ///
    /// # Errors
    /// [`TrafficError`] if they cannot start.
    fn start(&mut self, start: Instant) -> Result<Self::Running, TrafficError>;
}

/// The run's traffic, running.
pub trait Running {
    /// Completes only if a flow fails, with why; it may be waited for again.
    fn failed(&mut self) -> impl Future<Output = TrafficError> + Send;

    /// Stops every flow and waits until what they measured is written.
    fn stop(self) -> impl Future<Output = Result<(), TrafficError>> + Send;
}

/// The run's flows on a thread of their own, with a runtime of its own (ADR-110), their sockets
/// made in the namespaces under `netns`, their rows in the run's directory, whose record gets the
/// run's t = 0.
#[derive(Debug)]
pub struct ThreadedTraffic {
    flows: Vec<FlowPlan>,
    netns: PathBuf,
    dir: RunDir,
}

impl ThreadedTraffic {
    /// `flows`, of a run of `duration`, in the namespaces under `netns`, written into `dir`.
    #[must_use]
    pub fn new(flows: &[Flow], duration: Duration, netns: &Path, dir: RunDir) -> Self {
        Self {
            flows: FlowPlan::of(flows, duration),
            netns: netns.to_owned(),
            dir,
        }
    }
}

impl Traffic for ThreadedTraffic {
    type Running = FlowsThread;

    fn start(&mut self, start: Instant) -> Result<FlowsThread, TrafficError> {
        self.dir
            .record_start(Timestamp::now())
            .map_err(TrafficError::Output)?;
        let (rows, writer) = rows::start(&self.dir.flows(), &self.flows)?;
        let (stop, stopped) = oneshot::channel::<()>();
        let (done, finished) = oneshot::channel();
        let flows = self.flows.clone();
        let sockets = NetnsSockets::new(&self.netns);
        let start = start.into_std();
        let thread = std::thread::Builder::new()
            .name("flows".to_owned())
            .spawn(move || {
                let played = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(TrafficError::Runtime)
                    .and_then(|runtime| {
                        runtime.block_on(async {
                            let start = Instant::from_std(start);
                            tokio::select! {
                                biased;
                                _ = stopped => Ok(()),
                                e = play(&flows, &sockets, &rows, start) => Err(e),
                            }
                        })
                    });
                // The rows' channel closes here: the writer writes what is left and ends.
                drop(rows);
                // Nobody waits only if the run is gone already.
                drop(done.send(played));
            })
            .map_err(TrafficError::Thread)?;
        Ok(FlowsThread {
            stop: Some(stop),
            finished: Some(finished),
            threads: Some((thread, writer)),
        })
    }
}

/// The flows' thread and the rows' writer, running.
#[derive(Debug)]
pub struct FlowsThread {
    stop: Option<oneshot::Sender<()>>,
    /// The flows' result, until it is taken.
    finished: Option<oneshot::Receiver<Result<(), TrafficError>>>,
    threads: Option<(std::thread::JoinHandle<()>, Writer)>,
}

impl FlowsThread {
    /// Waits until both threads have ended, and the writer's result.
    async fn join(&mut self) -> Result<(), TrafficError> {
        let Some((flows, writer)) = self.threads.take() else {
            return Ok(());
        };
        tokio::task::spawn_blocking(move || {
            flows
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            writer.join()
        })
        .await
        .map_err(TrafficError::Task)?
        .map_err(TrafficError::Rows)
    }
}

impl Running for FlowsThread {
    async fn failed(&mut self) -> TrafficError {
        let Some(finished) = self.finished.as_mut() else {
            return future::pending().await;
        };
        // Only a failure ends the flows before they are stopped.
        let Ok(Err(error)) = finished.await else {
            self.finished = None;
            return future::pending().await;
        };
        self.finished = None;
        if matches!(error, TrafficError::WriterGone) {
            // The writer failed first: its own error says why.
            return self.join().await.err().unwrap_or(error);
        }
        error
    }

    async fn stop(mut self) -> Result<(), TrafficError> {
        if let Some(stop) = self.stop.take()
            && stop.send(()).is_err()
        {
            debug!("the flows' thread had ended on a failure");
        }
        let played = match self.finished.take() {
            Some(finished) => finished.await.unwrap_or(Ok(())),
            None => Ok(()),
        };
        let written = self.join().await;
        match played {
            Err(TrafficError::WriterGone) | Ok(()) => written,
            Err(error) => Err(error),
        }
    }
}

/// Why the run's traffic failed.
#[derive(Debug, Error)]
pub enum TrafficError {
    /// A flow's socket could not be made.
    #[error("a flow's socket")]
    Socket(#[source] PortError),
    /// A flow's receiver could not receive.
    #[error("flow {flow} cannot receive")]
    Receive {
        /// The flow.
        flow: FlowName,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A stream flow's listener could not take a connection.
    #[error("flow {flow} cannot take a connection")]
    Accept {
        /// The flow.
        flow: FlowName,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The rows' writer stopped; its own error, once known, replaces this.
    #[error("the rows' writer stopped")]
    WriterGone,
    /// The flows' rows could not be written.
    #[error("writing the flows' rows")]
    Rows(#[source] RowsError),
    /// The run's record could not be written.
    #[error("recording the run's start")]
    Output(#[source] OutputError),
    /// The flows' thread could not start.
    #[error("starting the flows' thread")]
    Thread(#[source] io::Error),
    /// The flows' runtime could not be built.
    #[error("building the flows' runtime")]
    Runtime(#[source] io::Error),
    /// Waiting for the threads failed.
    #[error("waiting for the flows' threads")]
    Task(#[source] tokio::task::JoinError),
}

impl From<WriterGone> for TrafficError {
    fn from(WriterGone: WriterGone) -> Self {
        Self::WriterGone
    }
}

impl From<RowsError> for TrafficError {
    fn from(error: RowsError) -> Self {
        Self::Rows(error)
    }
}

impl TrafficError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Socket(e) => e.kind(),
            Self::Receive { .. } => "flow-receive-failed",
            Self::Accept { .. } => "flow-accept-failed",
            Self::WriterGone => "rows-writer-gone",
            Self::Rows(e) => e.kind(),
            Self::Output(e) => e.kind(),
            Self::Thread(_) => "thread",
            Self::Runtime(_) => "runtime",
            Self::Task(_) => "task",
        }
    }
}

#[cfg(test)]
mod fake_net;
#[cfg(test)]
mod tests;
