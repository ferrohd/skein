// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the TLS sessions on the fake network, on a paused clock: real rustls on both ends,
//! over the fake's connections. And of the outcome a failed step's error gives.

use std::future;

use rstest::rstest;
use skein_common::testing::{node_id, secs};
use skein_sim_model::testing::static_node;

use super::super::fake_net::{FakeNet, Made};
use super::super::{FULL_SEGMENT, Job, Setting};
use super::*;
use crate::testbed::csv::Message;
use crate::testbed::fakes::run as run_of;

/// Bytes a second of the fake network's connections, each way: 1 Mb/s.
const NET_RATE: u64 = 125_000;

/// The plan of a `tcp_tls` flow from node 1's EUD to node 4's with `fields`, in a run of seed 3.
fn plan(fields: &str) -> FlowPlan {
    let run = run_of(&format!(
        "{}eud = {{ attached = true }}\n{}eud = {{ attached = true }}\n\
         [[traffic]]\nkind = \"tcp_tls\"\nfrom = 1\nto = 4\n{fields}\n",
        static_node(1, 0.0),
        static_node(4, 100.0)
    ));
    let mut plans = FlowPlan::of(run.flows(), &Setting::of(&run));
    assert_eq!(plans.len(), 1);
    plans.remove(0)
}

fn job(plan: &FlowPlan) -> SessionsJob {
    let Job::Sessions(job) = plan.job else {
        panic!("not a session flow: {:?}", plan.job);
    };
    job
}

/// The sessions `play` writes in `time` from now, the run's t = 0: each when it ended, and its
/// row.
async fn sessions_of<F>(
    time: Duration,
    play: impl FnOnce(Rows, Instant) -> F,
) -> Vec<(Duration, Session)>
where
    F: Future<Output = Result<Infallible, RecorderError<TrafficError>>>,
{
    let (rows, mut receiver) = Rows::channel();
    let collected = tokio::spawn(async move {
        let mut sessions = Vec::new();
        while let Some(message) = receiver.recv().await {
            match message {
                Message::Row((_, Row::Session { t, session, .. })) => sessions.push((t, session)),
                Message::Row((_, row @ (Row::Datagram(_) | Row::Stream { .. }))) => {
                    panic!("a session flow's {row:?}")
                }
                Message::Flush => {}
            }
        }
        sessions
    });
    let start = Instant::now();
    tokio::select! {
        error = play(rows, start) => panic!("the flow failed: {error:?}"),
        () = tokio::time::sleep(time) => {}
    }
    collected.await.expect("collected")
}

/// The sessions of `plan` on `net` in `time`, with the flow's own TLS.
async fn played(plan: &FlowPlan, net: &FakeNet, time: Duration) -> Vec<(Duration, Session)> {
    let tls = SessionTls::for_server(eud_address(job(plan).directed.receiver())).expect("set up");
    played_with(plan, net, &tls, time).await
}

/// The same with `tls`.
async fn played_with(
    plan: &FlowPlan,
    net: &FakeNet,
    tls: &SessionTls,
    time: Duration,
) -> Vec<(Duration, Session)> {
    let job = job(plan);
    sessions_of(time, |rows, start| async move {
        run(plan, job, tls, net, &rows, start).await
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn a_session_each_period_completes_with_the_times_it_reached_and_its_segment_size() {
    let net = FakeNet::new(NET_RATE);
    let plan = plan("every_s = 5\nsize_b = 65536\nstart_s = 10\nduration_s = 20");
    let sessions = played(&plan, &net, secs(35.0)).await;
    assert_eq!(
        sessions.len(),
        4,
        "from 10 s to 30 s, one every 5 s: {sessions:?}"
    );
    for (k, &(t, session)) in (0_u32..).zip(&sessions) {
        let started = secs(10.0) + Duration::from_secs(5) * k;
        let Session {
            number,
            started: session_started,
            end:
                SessionEnd::Completed(Answered {
                    connect,
                    handshake,
                    first_byte,
                    last_byte,
                }),
            bytes,
            mss,
        } = session
        else {
            panic!("session {k} did not complete: {session:?}");
        };
        assert_eq!(
            (number, session_started, bytes, mss),
            (k, started, 65_536, Some(FULL_SEGMENT)),
            "session {k}"
        );
        // The fake connects at once; then each step after the last.
        assert!(
            connect == Duration::ZERO
                && connect < handshake
                && handshake <= first_byte
                && first_byte <= last_byte,
            "session {k}: {session:?}"
        );
        // 64 KiB at 1 Mb/s take 0.52 s, with TLS's records and the handshake a little more.
        assert!(
            (secs(0.52)..secs(0.7)).contains(&last_byte),
            "session {k}: {last_byte:?}"
        );
        assert!(
            (started + last_byte..started + secs(5.0)).contains(&t),
            "session {k} ended at {t:?}"
        );
    }
    assert_eq!(
        net.made_as(),
        [(Endpoint::eud(node_id(4)), Made::Listener)],
        "the server's listener; the client's connections are the kernel's"
    );
}

#[rstest]
// The SYN gets no answer.
#[case::a_cut_over_the_start(
    16_384_u32,
    Some((secs(0.0), secs(6.0))),
    SessionFailure::ConnectTimeout,
    "connecting"
)]
// The handshake's later flights stall.
#[case::a_cut_from_1_ms(
    16_384,
    Some((secs(0.001), secs(6.0))),
    SessionFailure::HandshakeTimeout,
    "connected"
)]
#[case::a_response_longer_than_the_period_carries_at_1_mbps(
    1_048_576,
    None,
    SessionFailure::TransferTimeout,
    "answered"
)]
#[tokio::test(start_paused = true)]
async fn a_session_that_does_not_end_in_its_period_says_which_step_it_was_at(
    #[case] size: u32,
    #[case] cut: Option<(Duration, Duration)>,
    #[case] expected: SessionFailure,
    #[case] reached: &str,
) {
    let net = FakeNet::new(NET_RATE);
    if let Some((from, until)) = cut {
        let now = Instant::now();
        let from_now = |time| now.checked_add(time).expect("an instant");
        net.cut(from_now(from), from_now(until));
    }
    let plan = plan(&format!("every_s = 5\nsize_b = {size}\nduration_s = 5"));
    let sessions = played(&plan, &net, secs(6.0)).await;
    let [(t, session)] = sessions[..] else {
        panic!("{sessions:?}");
    };
    let (failure, progress) = failed(session);
    let at = match progress {
        Progress::Connecting => "connecting",
        Progress::Connected { .. } => "connected",
        Progress::Handshaken { .. } => "handshaken",
        Progress::Answered(_) => "answered",
    };
    assert_eq!(
        (failure, at, t),
        (expected, reached, secs(5.0)),
        "{session:?}"
    );
    assert!(session.bytes < u64::from(size), "{session:?}");
}

#[tokio::test(start_paused = true)]
async fn a_server_the_client_cannot_trust_fails_the_session_at_its_certificate() {
    let net = FakeNet::new(NET_RATE);
    let plan = plan("every_s = 5\nsize_b = 16384\nduration_s = 5");
    let to = eud_address(job(&plan).directed.receiver());
    let mine = SessionTls::for_server(to).expect("set up");
    let other = SessionTls::for_server(to).expect("set up");
    let tls = SessionTls {
        client: other.client,
        ..mine
    };
    let sessions = played_with(&plan, &net, &tls, secs(6.0)).await;
    let [(t, session)] = sessions[..] else {
        panic!("{sessions:?}");
    };
    let (failure, progress) = failed(session);
    assert_eq!(
        (failure, session.bytes, session.mss),
        (SessionFailure::BadCertificate, 0, Some(FULL_SEGMENT)),
        "{session:?}"
    );
    assert!(
        matches!(progress, Progress::Connected { .. }),
        "{session:?}"
    );
    assert!(t < secs(1.0), "refused at once, not at the deadline: {t:?}");
}

/// Why `session` failed, and how far it got; a completed one fails the test.
#[track_caller]
fn failed(session: Session) -> (SessionFailure, Progress) {
    match session.end {
        SessionEnd::Failed { failure, progress } => (failure, progress),
        SessionEnd::Completed(_) => panic!("{session:?} completed"),
    }
}

/// How a misbehaving server ends its answer.
#[derive(Debug, Clone, Copy)]
enum Ending {
    /// It closes the connection without `close_notify`.
    Drops,
    /// It sends `close_notify`.
    Closes,
}

#[rstest]
#[case::half_of_it_then_the_connection_closes(Ending::Drops, SessionFailure::Truncated)]
#[case::half_of_it_then_close_notify(Ending::Closes, SessionFailure::WrongLength)]
#[tokio::test(start_paused = true)]
async fn a_response_cut_short_is_truncated_or_of_the_wrong_length(
    #[case] ending: Ending,
    #[case] expected: SessionFailure,
) {
    let net = FakeNet::new(NET_RATE);
    let plan = plan("every_s = 5\nsize_b = 16384\nduration_s = 5");
    let job = job(&plan);
    let tls = SessionTls::for_server(eud_address(job.directed.receiver())).expect("set up");
    let listener = net
        .listen(Endpoint::eud(job.directed.receiver()))
        .await
        .expect("listening");
    let acceptor = TlsAcceptor::from(Arc::clone(&tls.server));
    let server = async {
        let stream = listener.accept().await.expect("a connection");
        let mut answer = acceptor.accept(stream).await.expect("a handshake");
        let mut request = [0; HEADER];
        answer.read_exact(&mut request).await.expect("the request");
        answer.write_all(&[0; 8192]).await.expect("half");
        answer.flush().await.expect("sent");
        match ending {
            Ending::Drops => drop(answer),
            Ending::Closes => answer.shutdown().await.expect("close_notify"),
        }
        future::pending::<Result<Infallible, RecorderError<TrafficError>>>().await
    };
    let client = Client {
        connector: TlsConnector::from(Arc::clone(&tls.client)),
        tls: &tls,
        target: SocketAddrV4::new(eud_address(job.directed.receiver()), listener.port()),
    };
    let sessions = sessions_of(secs(6.0), |rows, start| async move {
        let open = until_failure([open_sessions(&plan, job, &client, &net, &rows, start)]);
        tokio::try_join!(server, open).map(|(never, _)| never)
    })
    .await;
    let [(_, session)] = sessions[..] else {
        panic!("{sessions:?}");
    };
    assert_eq!(
        (failed(session).0, session.bytes),
        (expected, 8192),
        "{session:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_server_that_is_not_listening_refuses_the_connection() {
    let net = FakeNet::new(NET_RATE);
    let plan = plan("every_s = 5\nsize_b = 16384\nduration_s = 5");
    let job = job(&plan);
    let tls = SessionTls::for_server(eud_address(job.directed.receiver())).expect("set up");
    let client = Client {
        connector: TlsConnector::from(Arc::clone(&tls.client)),
        tls: &tls,
        target: SocketAddrV4::new(eud_address(job.directed.receiver()), 1),
    };
    let sessions = sessions_of(secs(6.0), |rows, start| async move {
        until_failure([open_sessions(&plan, job, &client, &net, &rows, start)]).await
    })
    .await;
    let [(_, session)] = sessions[..] else {
        panic!("{sessions:?}");
    };
    assert_eq!(
        (failed(session), session.mss),
        ((SessionFailure::Refused, Progress::Connecting), None),
    );
}

/// `error` as tokio-rustls hands a record's rustls error on (`common/mod.rs`).
fn tls(error: rustls::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[rstest]
// The six words a stream's `CloseReason` has too, for the same kinds.
#[case::reset(io::ErrorKind::ConnectionReset.into(), SessionFailure::Reset)]
#[case::aborted(io::ErrorKind::ConnectionAborted.into(), SessionFailure::Aborted)]
#[case::broken_pipe(io::ErrorKind::BrokenPipe.into(), SessionFailure::BrokenPipe)]
#[case::host_unreachable(io::ErrorKind::HostUnreachable.into(), SessionFailure::HostUnreachable)]
#[case::network_unreachable(
    io::ErrorKind::NetworkUnreachable.into(),
    SessionFailure::NetworkUnreachable
)]
#[case::another_kind(io::ErrorKind::Other.into(), SessionFailure::IoError)]
// The session's own.
#[case::refused(io::ErrorKind::ConnectionRefused.into(), SessionFailure::Refused)]
#[case::an_unexpected_end(io::ErrorKind::UnexpectedEof.into(), SessionFailure::Truncated)]
// rustls's unclean close (`conn.rs`) carries a message, not a rustls error: its kind decides.
#[case::rustls_unclean_close(
    io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "peer closed connection without sending TLS close_notify",
    ),
    SessionFailure::Truncated
)]
// A rustls error decides before the kind; without one, `InvalidData` is any other.
#[case::a_certificate_rustls_refused(
    tls(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer)),
    SessionFailure::BadCertificate
)]
#[case::an_alert_received(
    tls(rustls::Error::AlertReceived(rustls::AlertDescription::HandshakeFailure)),
    SessionFailure::TlsAlert
)]
#[case::another_rustls_error(tls(rustls::Error::DecryptError), SessionFailure::TlsError)]
#[case::invalid_data(io::ErrorKind::InvalidData.into(), SessionFailure::IoError)]
fn a_failed_step_ends_its_session_in_a_stable_word(
    #[case] error: io::Error,
    #[case] expected: SessionFailure,
    #[values(
        SessionFailure::ConnectTimeout,
        SessionFailure::HandshakeTimeout,
        SessionFailure::TransferTimeout
    )]
    step: SessionFailure,
) {
    assert_eq!(outcome(&error, step), expected);
}

#[rstest]
fn a_kernels_time_out_is_the_steps_own(
    #[values(
        SessionFailure::ConnectTimeout,
        SessionFailure::HandshakeTimeout,
        SessionFailure::TransferTimeout
    )]
    step: SessionFailure,
) {
    assert_eq!(outcome(&io::ErrorKind::TimedOut.into(), step), step);
}

#[tokio::test(start_paused = true)]
async fn a_sessions_answer_holds_no_record_of_zeros_in_its_future() {
    let net = FakeNet::new(NET_RATE);
    let plan = plan("every_s = 5\nsize_b = 65536");
    let job = job(&plan);
    let tls = SessionTls::for_server(eud_address(job.directed.receiver())).expect("set up");
    let listener = net
        .listen(Endpoint::eud(job.directed.receiver()))
        .await
        .expect("listening");
    let target = SocketAddrV4::new(eud_address(job.directed.receiver()), listener.port());
    let stream = net
        .connect(Endpoint::eud(job.directed.sender()), target)
        .await
        .expect("connected");
    let acceptor = TlsAcceptor::from(Arc::clone(&tls.server));
    let answering = answer(&plan, job, &acceptor, stream);
    // Its response's records come from a static (`ZEROS`), not from an array of its own.
    let size = size_of_val(&answering);
    assert!(size < RECORD, "{size} bytes");
}
