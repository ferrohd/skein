// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A `tcp_tls` flow's sessions (ADR-126), each an HTTPS-like transaction of RFC 9411 §7.8 between
//! two EUDs: session k starts k periods after the window opens, and has until the next is due.
//!
//! 1. The client connects from its EUD to the server's listener.
//! 2. A full TLS 1.3 handshake (`tls`).
//! 3. The client sends its request: the datagram header of `packet`, naming the session.
//! 4. The server answers with the flow's size in zeros, in records of [`RECORD`] bytes, then its
//!    `close_notify`; the client reads it all, then sends its own.
//!
//! The client writes a row when the session ends: how it ended, when it reached each step, the
//! response's bytes and the connection's segment size then (`rows`). The server only logs what
//! fails on its side: the client's row says how the session ended.

use std::convert::Infallible;
use std::future::Future;
use std::io;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use futures::TryFutureExt as _;
use skein_common::identity::NodeId;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tracing::{debug, info};

use super::packet::{HEADER, Header};
use super::rows::{Answered, Progress, Row, Rows, Session, SessionEnd, SessionFailure};
use super::schedule::Schedule;
use super::tls::SessionTls;
use super::{
    Connection, Endpoint, FlowPlan, Listener, Sockets, TrafficError, accept_each, at, until_failure,
};
use crate::testbed::clock::since;
use crate::testbed::plan::eud_address;
use crate::testbed::recorder::RecorderError;

/// The most a TLS record holds (RFC 8446 §5.1): the server writes its response in pieces of it,
/// and the client reads in pieces of it.
const RECORD: usize = 16_384;

/// A `tcp_tls` flow between two EUDs: a session every `every`, each answered with `size` bytes.
#[derive(Debug, Clone, Copy)]
pub(super) struct SessionsJob {
    /// The client's node.
    pub(super) from: NodeId,
    /// The server's node.
    pub(super) to: NodeId,
    /// How often a session starts, and how long it may take.
    pub(super) every: Duration,
    /// Each response's bytes.
    pub(super) size: u32,
}

/// A session flow: its certificates, its server, and its client, which runs a session each
/// period of the window.
pub(super) async fn sessions<S: Sockets>(
    flow: &FlowPlan,
    job: SessionsJob,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let tls = SessionTls::for_server(eud_address(job.to)).map_err(TrafficError::Tls)?;
    run(flow, job, &tls, sockets, rows, start).await
}

/// The same with the ends of `tls`, which the tests make disagree.
pub(super) async fn run<S: Sockets>(
    flow: &FlowPlan,
    job: SessionsJob,
    tls: &SessionTls,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let listener = sockets
        .listen(Endpoint::eud(job.to))
        .await
        .map_err(TrafficError::Socket)?;
    let target = SocketAddrV4::new(eud_address(job.to), listener.port());
    let acceptor = TlsAcceptor::from(Arc::clone(&tls.server));
    let serve = accept_each(flow, &listener, |stream| {
        answer(flow, job, &acceptor, stream)
    })
    .err_into();
    let client = Client {
        connector: TlsConnector::from(Arc::clone(&tls.client)),
        tls,
        target,
    };
    let open = until_failure([open_sessions(flow, job, &client, sockets, rows, start)]);
    tokio::try_join!(serve, open).map(|(never, _)| never)
}

/// Answers a session on `stream` within the flow's period: the handshake, the request, the
/// response and `close_notify`.
async fn answer<C: Connection>(
    flow: &FlowPlan,
    job: SessionsJob,
    acceptor: &TlsAcceptor,
    stream: C,
) {
    let answered = timeout(job.every, async {
        let mut tls = acceptor.accept(stream).await?;
        let mut request = [0; HEADER];
        tls.read_exact(&mut request).await?;
        let pieces = [0; RECORD];
        let mut left = usize::try_from(job.size).unwrap_or(usize::MAX);
        while left > 0 {
            let piece = pieces.get(..left.min(RECORD)).unwrap_or_default();
            tls.write_all(piece).await?;
            left = left.saturating_sub(piece.len());
        }
        tls.shutdown().await?;
        io::Result::Ok(Header::read(&request).map(|header| header.seq))
    })
    .await;
    match answered {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => debug!(flow = %flow.name, %error, "a session's answer failed"),
        Err(_) => debug!(flow = %flow.name, "a session's answer ran out of time"),
    }
}

/// A flow's client: its connector, its ends' names and the server's address.
struct Client<'a> {
    connector: TlsConnector,
    tls: &'a SessionTls,
    target: SocketAddrV4,
}

/// Runs a session each period from the window's start until its end, and writes its row when it
/// ends.
async fn open_sessions<S: Sockets>(
    flow: &FlowPlan,
    job: SessionsJob,
    client: &Client<'_>,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<(), RecorderError<TrafficError>> {
    let dues = Schedule::every(job.every).due_from(at(start, flow.start), at(start, flow.end));
    let (mut completed, mut failed) = (0_u64, 0_u64);
    for (number, due) in dues {
        sleep_until(due).await;
        let session = session(flow, job, client, sockets, number, start).await;
        match session.end {
            SessionEnd::Completed(_) => completed = completed.saturating_add(1),
            SessionEnd::Failed { failure, .. } => {
                failed = failed.saturating_add(1);
                debug!(flow = %flow.name, number, outcome = %failure, "a session failed");
            }
        }
        let row = Row::Session {
            t: since(start),
            sender: job.from,
            receiver: job.to,
            session,
        };
        rows.send((flow.index, row)).await?;
    }
    info!(flow = %flow.name, completed, failed, "the flow's window closed");
    Ok(())
}

/// `future`'s output if it is ready by `deadline`; `None` if not. Without a deadline, it waits.
async fn within<F: Future>(deadline: Option<Instant>, future: F) -> Option<F::Output> {
    match deadline {
        Some(deadline) => timeout_at(deadline, future).await.ok(),
        None => Some(future.await),
    }
}

/// Session `number`, from now until the next is due.
async fn session<S: Sockets>(
    flow: &FlowPlan,
    job: SessionsJob,
    client: &Client<'_>,
    sockets: &S,
    number: u32,
    start: Instant,
) -> Session {
    let opened = Instant::now();
    let deadline = opened.checked_add(job.every);
    let elapsed = || Instant::now().saturating_duration_since(opened);
    let mut session = Partial {
        number,
        // The instant its times are from: a later reading would put its end after the row's time.
        started: opened.saturating_duration_since(start),
        progress: Progress::Connecting,
        bytes: 0,
        mss: None,
    };
    let stream = match within(
        deadline,
        sockets.connect(Endpoint::eud(job.from), client.target),
    )
    .await
    {
        Some(Ok(stream)) => stream,
        Some(Err(error)) => {
            return session.failed(outcome(&error, SessionFailure::ConnectTimeout));
        }
        None => return session.failed(SessionFailure::ConnectTimeout),
    };
    let connect = elapsed();
    session.progress = Progress::Connected { connect };
    session.mss = stream.max_segment();
    let server = client.tls.server_name.clone();
    let mut tls = match within(deadline, client.connector.connect(server, stream)).await {
        Some(Ok(tls)) => tls,
        Some(Err(error)) => {
            return session.failed(outcome(&error, SessionFailure::HandshakeTimeout));
        }
        None => return session.failed(SessionFailure::HandshakeTimeout),
    };
    let handshake = elapsed();
    session.progress = Progress::Handshaken { connect, handshake };
    let mut bytes = 0_u64;
    let mut arrivals: Option<(Duration, Duration)> = None;
    let transfer = async {
        let mut request = [0; HEADER];
        Header {
            flow: flow.index,
            seq: u64::from(number),
            sent: since(start),
        }
        .write(&mut request);
        tls.write_all(&request).await?;
        tls.flush().await?;
        let mut buffer = vec![0; RECORD];
        loop {
            match tls.read(&mut buffer).await? {
                0 => return io::Result::Ok(()),
                length => {
                    let now = elapsed();
                    bytes = bytes.saturating_add(u64::try_from(length).unwrap_or(u64::MAX));
                    arrivals = Some((arrivals.map_or(now, |(first, _)| first), now));
                }
            }
        }
    };
    let transferred = within(deadline, transfer).await;
    session.bytes = bytes;
    let answered = arrivals.map(|(first_byte, last_byte)| Answered {
        connect,
        handshake,
        first_byte,
        last_byte,
    });
    if let Some(answered) = answered {
        session.progress = Progress::Answered(answered);
    }
    // A response of the flow's size, at least a byte, arrived: so did its first and last bytes.
    let ending = match (transferred, answered) {
        (Some(Ok(())), Some(answered)) if bytes == u64::from(job.size) => Ok(answered),
        (Some(Ok(())), _) => Err(SessionFailure::WrongLength),
        (Some(Err(error)), _) => Err(outcome(&error, SessionFailure::TransferTimeout)),
        (None, _) => Err(SessionFailure::TransferTimeout),
    };
    if ending.is_ok() {
        // The client's own close_notify, as a well-behaved client sends it; the session is done
        // whether or not it gets through.
        drop(within(deadline, tls.shutdown()).await);
    }
    session.mss = tls.get_ref().0.max_segment().or(session.mss);
    match ending {
        Ok(answered) => session.completed(answered),
        Err(failure) => session.failed(failure),
    }
}

/// A session so far: its number, when it started, how far it got, the response's bytes that
/// arrived and its connection's segment size.
#[derive(Debug, Clone, Copy)]
struct Partial {
    number: u32,
    started: Duration,
    progress: Progress,
    bytes: u64,
    mss: Option<u16>,
}

impl Partial {
    /// The session, completed: `answered` says when it got through each step.
    const fn completed(self, answered: Answered) -> Session {
        self.ended(SessionEnd::Completed(answered))
    }

    /// The session, failed so where it got to.
    const fn failed(self, failure: SessionFailure) -> Session {
        self.ended(SessionEnd::Failed {
            failure,
            progress: self.progress,
        })
    }

    const fn ended(self, end: SessionEnd) -> Session {
        Session {
            number: self.number,
            started: self.started,
            end,
            bytes: self.bytes,
            mss: self.mss,
        }
    }
}

/// How a session ended whose step failed with `error`; a timeout of the kernel's counts as the
/// step's own, `timed_out`.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "io::ErrorKind and rustls::Error are foreign and grow; any other is an io-error or a \
              tls-error"
)]
fn outcome(error: &io::Error, timed_out: SessionFailure) -> SessionFailure {
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        Some(rustls::Error::InvalidCertificate(_)) => return SessionFailure::BadCertificate,
        Some(rustls::Error::AlertReceived(_)) => return SessionFailure::TlsAlert,
        Some(_) => return SessionFailure::TlsError,
        None => {}
    }
    match error.kind() {
        io::ErrorKind::UnexpectedEof => SessionFailure::Truncated,
        io::ErrorKind::TimedOut => timed_out,
        io::ErrorKind::ConnectionRefused => SessionFailure::Refused,
        io::ErrorKind::ConnectionReset => SessionFailure::Reset,
        io::ErrorKind::ConnectionAborted => SessionFailure::Aborted,
        io::ErrorKind::BrokenPipe => SessionFailure::BrokenPipe,
        io::ErrorKind::HostUnreachable => SessionFailure::HostUnreachable,
        io::ErrorKind::NetworkUnreachable => SessionFailure::NetworkUnreachable,
        _ => SessionFailure::IoError,
    }
}

#[cfg(test)]
mod tests;
