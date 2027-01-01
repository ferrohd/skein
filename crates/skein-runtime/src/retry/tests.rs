// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the retry rules against the ADRs written as data, and of retried requests against a
//! daemon's API on a socket in a temporary directory, on paused time, whose instants are the
//! backoff's and whose request counts show what reached the server.

use std::convert::Infallible;
use std::fmt::Write as _;
use std::future::Future;
use std::iter;
use std::os::unix::net::UnixListener as StdListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode as AxumStatus;
use axum::routing::get;
use rstest::rstest;
use skein_common::api_path::ApiPath;
use skein_common::testing::{assert_text_forms, logged_from, ms, secs};
use skein_http::Precondition;
use skein_http::testing::tag;
use tokio::net::UnixSocket;
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep, timeout};
use tracing::Level;

use super::*;
use crate::client::Body;
use crate::server::Access;
use crate::test_support::api_with;
use crate::testing::{TempSocket, served};
use crate::{Ended, SocketPath, Task, TaskName};

const STATE: ApiPath = ApiPath::new("/state");

/// The kinds of failure to open that ADR-184 item 4 and ADR-207 open a request of `class` again
/// after: the rules as data, which [`Retry::after_open`] must follow.
const fn opened_again(class: RequestClass) -> &'static [OpenErrorKind] {
    match class {
        RequestClass::Idempotent => &[
            OpenErrorKind::SocketMissing,
            OpenErrorKind::Refused,
            OpenErrorKind::Busy,
        ],
        RequestClass::PlainPost => &[OpenErrorKind::SocketMissing, OpenErrorKind::Refused],
    }
}

/// The kinds of failed exchange that ADR-184 item 4 and ADR-207 send an idempotent request again
/// after, which [`Retry::after_exchange`] must follow; a plain POST is never sent again, and
/// [`plain_post_exchange`] names these `PlainPost`.
const SENT_AGAIN: &[ExchangeErrorKind] = &[
    ExchangeErrorKind::ClosedBeforeReply,
    ExchangeErrorKind::Timeout,
    ExchangeErrorKind::Unavailable,
];

/// A table's cell: what the rules make of a failure.
fn outcome(retry: Retry) -> String {
    match retry {
        Retry::Again(why) => format!("again ({why})"),
        Retry::Never(why) => format!("never ({why})"),
    }
}

/// A POST conditional on the file of the strong tag `"9f86"`.
fn conditional_on_a_revision() -> Request {
    Request::PostConditional {
        path: STATE,
        precondition: Precondition::of(Some(tag("9f86"))),
        body: Body::EMPTY,
    }
}

/// A POST conditional on no file (`If-None-Match: *`).
fn conditional_on_no_file() -> Request {
    Request::PostConditional {
        path: STATE,
        precondition: Precondition::of(None),
        body: Body::EMPTY,
    }
}

/// A daemon's route that answers `{}`.
fn state() -> Router {
    Router::new().route(STATE.as_str(), get(|| async { "{}" }))
}

/// A route that answers every method with `answer` of the requests seen before, counting them in
/// `count`.
fn counted(
    count: &Arc<AtomicU32>,
    answer: impl Fn(u32) -> (AxumStatus, &'static str) + Clone + Send + Sync + 'static,
) -> Router {
    let count = Arc::clone(count);
    let handler = move || {
        let seen = count.fetch_add(1, Ordering::Relaxed);
        std::future::ready(answer(seen))
    };
    Router::new().route(
        STATE.as_str(),
        get(handler.clone()).put(handler.clone()).post(handler),
    )
}

/// Serves `routes` on `socket` from `after` on, as a task until its stop.
fn served_after(
    routes: Router,
    socket: &SocketPath,
    after: Duration,
) -> Task<Result<(), Infallible>> {
    let socket = socket.clone();
    Task::spawn(TaskName::new("server"), async move |stop| {
        sleep(after).await;
        let listening = api_with(routes)
            .bind(&socket, Access::Inherit)
            .await
            .expect("binds");
        listening.serve(stop).await
    })
}

/// `work`'s output, run on a paused current-thread runtime, and what it logged at debug level and
/// above: each line without its time, and `socket`'s temporary path as `[socket]`, what stays from
/// run to run.
fn logged_on_paused_time<T>(socket: &TempSocket, work: impl Future<Output = T>) -> (T, String) {
    let mut output = None;
    let log = logged_from(Level::DEBUG, || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .expect("a runtime");
        output = Some(runtime.block_on(work));
    });
    let socket_path = socket.path().as_path().display().to_string();
    let lines: Vec<String> = log
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(_time, line)| line.trim_start().replace(&socket_path, "[socket]"))
        .collect();
    (output.expect("the work ran"), lines.join("\n"))
}

#[test]
fn the_delays_grow_by_1_6_from_1_s_to_15_s() {
    let mut backoff = Backoff::new();
    let delays: Vec<Duration> = iter::repeat_with(|| backoff.next_delay()).take(8).collect();
    assert_eq!(
        delays,
        [
            Duration::from_secs(1),
            Duration::from_millis(1_600),
            Duration::from_millis(2_560),
            Duration::from_millis(4_096),
            Duration::from_micros(6_553_600),
            Duration::from_micros(10_485_760),
            Duration::from_secs(15),
            Duration::from_secs(15),
        ]
    );
}

#[rstest]
fn a_connection_is_opened_again_exactly_where_the_adrs_say(
    #[values(RequestClass::Idempotent, RequestClass::PlainPost)] class: RequestClass,
) {
    for &kind in OpenErrorKind::VARIANTS {
        let again = matches!(Retry::after_open(class, kind), Retry::Again(_));
        assert_eq!(
            again,
            opened_again(class).contains(&kind),
            "{class:?} {kind}"
        );
    }
}

#[test]
fn an_idempotent_request_is_sent_again_exactly_where_the_adrs_say() {
    for &kind in ExchangeErrorKind::VARIANTS {
        let again = matches!(Retry::after_exchange(kind), Retry::Again(_));
        assert_eq!(again, SENT_AGAIN.contains(&kind), "{kind}");
    }
}

#[test]
fn a_plain_post_whose_exchange_failed_is_plain_post_where_an_idempotent_one_is_sent_again() {
    for &kind in ExchangeErrorKind::VARIANTS {
        let expected = if SENT_AGAIN.contains(&kind) {
            Never::PlainPost
        } else {
            Never::Final
        };
        assert_eq!(plain_post_exchange(kind), expected, "{kind}");
    }
}

#[test]
fn the_tables_of_both_phases_read_as_their_snapshots() {
    let mut opening = String::from("open failure | idempotent | plain POST\n");
    for &kind in OpenErrorKind::VARIANTS {
        let idempotent = outcome(Retry::after_open(RequestClass::Idempotent, kind));
        let plain_post = outcome(Retry::after_open(RequestClass::PlainPost, kind));
        writeln!(opening, "{kind} | {idempotent} | {plain_post}").expect("written");
    }
    insta::assert_snapshot!("opening", opening);
    let mut exchanging = String::from("exchange failure | idempotent | plain POST\n");
    for &kind in ExchangeErrorKind::VARIANTS {
        let idempotent = outcome(Retry::after_exchange(kind));
        let plain_post = outcome(Retry::Never(plain_post_exchange(kind)));
        writeln!(exchanging, "{kind} | {idempotent} | {plain_post}").expect("written");
    }
    insta::assert_snapshot!("exchanging", exchanging);
}

#[test]
fn retry_reasons_print_as_their_labels_and_parse_back() {
    assert_text_forms::<Again>(&["no-listener", "unserved"]);
    assert_text_forms::<Never>(&["plain-post", "final"]);
}

/// tokio's timer rounds each deadline up to the millisecond, so the delay of 6.5536 s from 9.256 s
/// ends at 15.810 s, not 15.8096 s (each instant reproduced 20 times in the spike of 2026-12-31).
#[rstest]
#[case::half_a_second(ms(500), ms(1_000))]
#[case::two_seconds(ms(2_000), ms(2_600))]
#[case::five_seconds(ms(5_000), ms(5_160))]
#[case::nine_seconds(ms(9_000), ms(9_256))]
#[case::fifteen_seconds(ms(15_000), ms(15_810))]
#[case::half_a_minute(ms(30_000), ms(41_296))]
#[case::a_minute(ms(60_000), ms(71_296))]
#[tokio::test(start_paused = true)]
async fn the_server_is_reached_at_the_attempt_after_it_listens(
    #[case] listens_at: Duration,
    #[case] reached_at: Duration,
) {
    let socket = TempSocket::new();
    let start = Instant::now();
    let server = served_after(state(), socket.path(), listens_at);
    let reply = Client::new(socket.path().clone())
        .send_retrying(&Request::Get(STATE))
        .await
        .expect("a reply once it listens");
    assert_eq!((reply.body(), start.elapsed()), (&b"{}"[..], reached_at));
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[test]
fn a_plain_post_to_a_socket_that_refuses_opens_again_is_sent_once_and_logs_each_retry() {
    let socket = TempSocket::new();
    drop(StdListener::bind(socket.path().as_path()).expect("a socket that ends"));
    let count = Arc::new(AtomicU32::new(0));
    let (elapsed, log) = logged_on_paused_time(&socket, async {
        let start = Instant::now();
        let server = served_after(
            counted(&count, |_| (AxumStatus::OK, "{}")),
            socket.path(),
            secs(2.0),
        );
        let sent = Client::new(socket.path().clone())
            .send_retrying(&Request::Post(STATE, Body::EMPTY))
            .await;
        assert!(sent.is_ok(), "{sent:?}");
        let elapsed = start.elapsed();
        assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
        elapsed
    });
    assert_eq!((elapsed, count.load(Ordering::Relaxed)), (ms(2_600), 1));
    insta::assert_snapshot!(log);
}

#[tokio::test(start_paused = true)]
async fn a_plain_post_to_a_full_listen_queue_is_not_sent_again() {
    let socket = TempSocket::new();
    let listener = UnixSocket::new_stream().expect("a socket");
    listener.bind(socket.path().as_path()).expect("binds");
    // A queue of none: the first connect waits in it, the next meets `EAGAIN` (ADR-207).
    let _listening = listener.listen(0).expect("listens");
    let client = Client::new(socket.path().clone());
    let _waiting = client.open().await.expect("queued");
    let start = Instant::now();
    let request = Request::Post(STATE, Body::EMPTY);
    let failed = timeout(secs(60.0), client.send_retrying(&request))
        .await
        .expect("at once, no retry")
        .expect_err("not sent again");
    assert!(
        matches!(failed.error(), AttemptError::Open(OpenError::Busy { .. })),
        "{failed:?}"
    );
    assert_eq!(
        (failed.why(), failed.retries(), start.elapsed()),
        (Never::PlainPost, 0, Duration::ZERO)
    );
}

#[test]
fn a_get_is_sent_again_after_503_until_it_is_served_and_logs_each_retry() {
    let socket = TempSocket::new();
    let count = Arc::new(AtomicU32::new(0));
    let (elapsed, log) = logged_on_paused_time(&socket, async {
        let routes = counted(&count, |seen| {
            if seen < 2 {
                (AxumStatus::SERVICE_UNAVAILABLE, "starting")
            } else {
                (AxumStatus::OK, "{}")
            }
        });
        let server = served(api_with(routes), socket.path()).await;
        let start = Instant::now();
        let reply = Client::new(socket.path().clone())
            .send_retrying(&Request::Get(STATE))
            .await;
        assert!(reply.is_ok(), "served at the third attempt: {reply:?}");
        let elapsed = start.elapsed();
        assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
        elapsed
    });
    assert_eq!((elapsed, count.load(Ordering::Relaxed)), (ms(2_600), 3));
    insta::assert_snapshot!(log);
}

#[test]
fn a_request_answered_at_once_logs_nothing() {
    let socket = TempSocket::new();
    let ((), log) = logged_on_paused_time(&socket, async {
        let server = served(api_with(state()), socket.path()).await;
        let reply = Client::new(socket.path().clone())
            .send_retrying(&Request::Get(STATE))
            .await;
        assert!(reply.is_ok(), "{reply:?}");
        assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
    });
    assert_eq!(log, "");
}

#[tokio::test(start_paused = true)]
async fn a_plain_post_to_a_refusing_socket_served_later_with_404_is_sent_once_and_fails() {
    let socket = TempSocket::new();
    drop(StdListener::bind(socket.path().as_path()).expect("a socket that ends"));
    let count = Arc::new(AtomicU32::new(0));
    let start = Instant::now();
    let server = served_after(
        counted(&count, |_| (AxumStatus::NOT_FOUND, "no")),
        socket.path(),
        secs(2.0),
    );
    let failed = Client::new(socket.path().clone())
        .send_retrying(&Request::Post(STATE, Body::EMPTY))
        .await
        .expect_err("404");
    assert_eq!(
        (
            failed.kind(),
            failed.why(),
            failed.retries(),
            start.elapsed(),
            count.load(Ordering::Relaxed)
        ),
        (AttemptErrorKind::Status, Never::Final, 2, ms(2_600), 1)
    );
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[rstest]
#[case::a_plain_post_after_503(
    Request::Post(STATE, Body::EMPTY),
    AxumStatus::SERVICE_UNAVAILABLE,
    AttemptErrorKind::Unavailable,
    Never::PlainPost
)]
#[case::a_conditional_post_after_412(
    conditional_on_a_revision(),
    AxumStatus::PRECONDITION_FAILED,
    AttemptErrorKind::PreconditionFailed,
    Never::Final
)]
#[case::a_plain_post_after_404(
    Request::Post(STATE, Body::EMPTY),
    AxumStatus::NOT_FOUND,
    AttemptErrorKind::Status,
    Never::Final
)]
#[case::a_put_after_404(
    Request::Put(STATE, Body::EMPTY),
    AxumStatus::NOT_FOUND,
    AttemptErrorKind::Status,
    Never::Final
)]
#[case::a_get_after_500(
    Request::Get(STATE),
    AxumStatus::INTERNAL_SERVER_ERROR,
    AttemptErrorKind::Status,
    Never::Final
)]
#[tokio::test(start_paused = true)]
async fn a_failure_the_rules_do_not_send_again_ends_the_request_at_once(
    #[case] request: Request,
    #[case] status: AxumStatus,
    #[case] kind: AttemptErrorKind,
    #[case] why: Never,
) {
    let socket = TempSocket::new();
    let count = Arc::new(AtomicU32::new(0));
    let server = served(
        api_with(counted(&count, move |_| (status, "why"))),
        socket.path(),
    )
    .await;
    let start = Instant::now();
    let client = Client::new(socket.path().clone());
    let failed = timeout(secs(60.0), client.send_retrying(&request))
        .await
        .expect("at once, no retry")
        .expect_err("not sent again");
    assert_eq!(
        (
            failed.kind(),
            failed.why(),
            failed.retries(),
            start.elapsed(),
            count.load(Ordering::Relaxed)
        ),
        (kind, why, 0, Duration::ZERO, 1)
    );
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

/// Answers `{}`, the first request only after 20 s, past the client's timeout.
async fn slow_first(State(count): State<Arc<AtomicU32>>) -> &'static str {
    if count.fetch_add(1, Ordering::Relaxed) == 0 {
        sleep(secs(20.0)).await;
    }
    "{}"
}

#[rstest]
#[case::a_get(Request::Get(STATE), Ok(()), ms(11_000), 2)]
#[case::a_put(Request::Put(STATE, Body::EMPTY), Ok(()), ms(11_000), 2)]
#[case::a_post_conditional_on_a_revision(conditional_on_a_revision(), Ok(()), ms(11_000), 2)]
#[case::a_post_conditional_on_no_file(conditional_on_no_file(), Ok(()), ms(11_000), 2)]
#[case::a_plain_post(
    Request::Post(STATE, Body::EMPTY),
    Err((AttemptErrorKind::Timeout, Never::PlainPost)),
    ms(10_000),
    1
)]
#[tokio::test(start_paused = true)]
async fn a_request_that_timed_out_is_sent_again_unless_it_is_a_plain_post(
    #[case] request: Request,
    #[case] expected: Result<(), (AttemptErrorKind, Never)>,
    #[case] ended_at: Duration,
    #[case] requests: u32,
) {
    let socket = TempSocket::new();
    let count = Arc::new(AtomicU32::new(0));
    let first_is_late = Router::new()
        .route(
            STATE.as_str(),
            get(slow_first).put(slow_first).post(slow_first),
        )
        .with_state(Arc::clone(&count));
    let server = served(api_with(first_is_late), socket.path()).await;
    let start = Instant::now();
    let sent = Client::new(socket.path().clone())
        .send_retrying(&request)
        .await;
    let ended = start.elapsed();
    assert_eq!(
        (
            sent.map(drop).map_err(|e| (e.kind(), e.why())),
            ended,
            count.load(Ordering::Relaxed)
        ),
        (expected, ended_at, requests)
    );
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

/// A 412 after a retry may answer the request's own first attempt, which ran while its reply was
/// lost (`Never::Final`, `NotRetried::retries`).
#[rstest]
#[tokio::test(start_paused = true)]
async fn a_conditional_post_that_timed_out_and_whose_repeat_is_stale_ends_with_412(
    #[values(conditional_on_a_revision(), conditional_on_no_file())] request: Request,
) {
    let socket = TempSocket::new();
    let count = Arc::new(AtomicU32::new(0));
    let seen = Arc::clone(&count);
    let routes = Router::new().route(
        STATE.as_str(),
        axum::routing::post(move || {
            let seen = seen.fetch_add(1, Ordering::Relaxed);
            async move {
                if seen == 0 {
                    // The first runs, and its reply comes after the client gave up on it.
                    sleep(secs(20.0)).await;
                    (AxumStatus::OK, "{}")
                } else {
                    (AxumStatus::PRECONDITION_FAILED, "stale")
                }
            }
        }),
    );
    let server = served(api_with(routes), socket.path()).await;
    let start = Instant::now();
    let client = Client::new(socket.path().clone());
    let failed = timeout(secs(60.0), client.send_retrying(&request))
        .await
        .expect("the repeat's 412 ends it")
        .expect_err("stale at its repeat");
    assert!(
        matches!(
            failed.error(),
            AttemptError::Exchange {
                error: ExchangeError::PreconditionFailed { .. },
                ..
            }
        ),
        "{failed:?}"
    );
    assert_eq!(
        (
            failed.why(),
            failed.retries(),
            start.elapsed(),
            count.load(Ordering::Relaxed)
        ),
        (Never::Final, 1, ms(11_000), 2)
    );
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[tokio::test(start_paused = true)]
async fn a_retrying_request_ends_with_its_task_and_leaves_none() {
    let socket = TempSocket::new();
    let client = Client::new(socket.path().clone());
    let task = Task::spawn(TaskName::new("client"), async move |stop| {
        let request = Request::Get(STATE);
        tokio::select! {
            sent = client.send_retrying(&request) => Some(sent.map(drop).map_err(|e| e.kind())),
            () = stop.requested() => None,
        }
    });
    sleep(secs(30.0)).await;
    assert!(matches!(task.stop().await, Ended::Returned(None)));
    assert_eq!(Handle::current().metrics().num_alive_tasks(), 0);
}
