// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a daemon's API on a socket in a temporary directory, read through the client: the
//! round trip, the event streams, the stop and the abort that leave no task, the body limit, and
//! the socket file and its access.

use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixListener as StdListener;

use axum::body::Bytes;
use axum::routing::put;
use rstest::rstest;
use serde_json::{Value, json};
use skein_api::fixtures::radiod::STATUS_FRESH_NODE;
use skein_api::radiod::Status;
use skein_common::api_path::ApiPath;
use skein_common::testing::{assert_text_forms, ms};
use tokio::net::UnixSocket;
use tokio::runtime::Handle;
use tokio::time::sleep;

use super::*;
use crate::metrics::MetricsBuilder;
use crate::test_support::api_with;
use crate::testing::{TempSocket, served};
use crate::{AttemptError, Body, Client, Ended, ExchangeError, Request, Service, StatusCode};

const GET_STATUS: Request = Request::Get(STATUS);
const GET_METRICS: Request = Request::Get(METRICS);
const GET_EVENTS: Request = Request::Get(EVENTS);
const ECHO: ApiPath = ApiPath::new("/echo");

/// Waits until `events` has `count` receivers: the streams of clients connected.
async fn subscribed<E>(events: &broadcast::Sender<E>, count: usize) {
    while events.receiver_count() < count {
        sleep(ms(1)).await;
    }
}

/// A server's error, refused at the bind, by its kind.
async fn refused(socket: &SocketPath, access: Access) -> Option<ServeErrorKind> {
    api_with(Router::new())
        .bind(socket, access)
        .await
        .err()
        .map(|error| error.kind())
}

#[tokio::test(start_paused = true)]
async fn a_round_trip_reads_the_status_the_metrics_and_one_event() {
    let socket = TempSocket::new();
    let status: Status = serde_json::from_str(STATUS_FRESH_NODE).expect("the golden status");
    let (_publish, snapshot) = watch::channel(status.clone());
    let (events, _) = broadcast::channel::<Value>(16);
    let api =
        Api::new(snapshot, MetricsBuilder::new(Service::Radiod).build()).events(events.clone());
    let server = served(api, socket.path()).await;
    let client = Client::new(socket.path().clone());

    let read = client.send(&GET_STATUS).await.expect("the status");
    assert_eq!(read.json::<Status>().expect("a status"), status);
    let page = client.send(&GET_METRICS).await.expect("the metrics");
    assert!(page.body().ends_with(b"# EOF\n"), "{page:?}");

    let stream = client.send(&GET_EVENTS);
    let publish_then_stop = async {
        subscribed(&events, 1).await;
        events
            .send(json!({"band": "mesh24"}))
            .expect("a subscriber");
        sleep(ms(10)).await;
        server.stop().await
    };
    let (streamed, ended) = tokio::join!(stream, publish_then_stop);
    assert_eq!(
        streamed.expect("the stream, ended at the stop").body(),
        b"data: {\"band\":\"mesh24\"}\n\n"
    );
    assert!(matches!(ended, Ended::Returned(Ok(()))), "{ended:?}");
    assert!(!socket.path().as_path().exists(), "the socket file removed");
}

#[tokio::test(start_paused = true)]
async fn the_stop_ends_an_open_event_stream_and_an_idle_connection_and_leaves_no_task() {
    let socket = TempSocket::new();
    let (events, _) = broadcast::channel::<Value>(16);
    let server = served(
        api_with(Router::new()).events(events.clone()),
        socket.path(),
    )
    .await;
    let client = Client::new(socket.path().clone());
    let idle = UnixStream::connect(socket.path().as_path())
        .await
        .expect("connects");
    let stream = client.send(&GET_EVENTS);
    let stop = async {
        subscribed(&events, 1).await;
        server.stop().await
    };
    let (streamed, ended) = tokio::join!(stream, stop);
    assert_eq!(streamed.expect("ended at the stop").body(), b"");
    assert!(matches!(ended, Ended::Returned(Ok(()))), "{ended:?}");
    drop(idle);
    sleep(ms(10)).await;
    assert_eq!(Handle::current().metrics().num_alive_tasks(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_aborted_server_ends_its_streams_and_tasks_and_removes_its_socket() {
    let socket = TempSocket::new();
    let (events, _) = broadcast::channel::<Value>(16);
    let listening = api_with(Router::new())
        .events(events.clone())
        .bind(socket.path(), Access::Inherit)
        .await
        .expect("binds");
    let stop = Stop::of(CancellationToken::new());
    let server = tokio::spawn(listening.serve(stop.clone()));
    let client = Client::new(socket.path().clone());
    let idle = UnixStream::connect(socket.path().as_path())
        .await
        .expect("connects");
    let stream = client.send(&GET_EVENTS);
    let abort = async {
        subscribed(&events, 1).await;
        server.abort();
    };
    let (streamed, ()) = tokio::join!(stream, abort);
    assert_eq!(streamed.expect("ended at the abort").body(), b"");
    drop(idle);
    sleep(ms(10)).await;
    assert_eq!(Handle::current().metrics().num_alive_tasks(), 0);
    assert!(!socket.path().as_path().exists(), "the socket file removed");
    assert!(!stop.is_requested(), "the abort, not the stop, ended it");
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_lags_behind_its_channel_ends() {
    let socket = TempSocket::new();
    let (events, _) = broadcast::channel::<Value>(1);
    let server = served(
        api_with(Router::new()).events(events.clone()),
        socket.path(),
    )
    .await;
    let client = Client::new(socket.path().clone());
    let stream = client.send(&GET_EVENTS);
    let lag = async {
        subscribed(&events, 1).await;
        for n in 0..3 {
            events.send(json!(n)).expect("a subscriber");
        }
    };
    let (streamed, ()) = tokio::join!(stream, lag);
    assert!(streamed.is_ok(), "ended without the stop: {streamed:?}");
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[tokio::test(start_paused = true)]
async fn a_daemons_route_is_served_beside_the_built_in_ones() {
    let socket = TempSocket::new();
    let state = Router::new().route("/state", get(|| async { "{\"plan\":null}" }));
    let server = served(api_with(state), socket.path()).await;
    let client = Client::new(socket.path().clone());
    let read = client
        .send(&Request::Get(ApiPath::new("/state")))
        .await
        .expect("the daemon's route");
    assert_eq!(read.body(), b"{\"plan\":null}");
    assert_eq!(
        client.send(&GET_STATUS).await.expect("/status").body(),
        b"null"
    );
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[test]
#[should_panic(expected = "Overlapping method route")]
fn a_daemons_route_over_a_built_in_one_panics() {
    drop(api_with(
        Router::new().route(STATUS.as_str(), get(|| async { "mine" })),
    ));
}

/// A route whose handler panics, as a bug in a daemon's handler would.
async fn panicking() -> &'static str {
    panic!("a handler's bug");
}

#[tokio::test(start_paused = true)]
async fn a_handlers_panic_ends_only_its_connection() {
    let socket = TempSocket::new();
    let routes = Router::new().route("/bug", get(panicking));
    let server = served(api_with(routes), socket.path()).await;
    let client = Client::new(socket.path().clone());
    let panicked = client.send(&Request::Get(ApiPath::new("/bug"))).await;
    assert!(
        matches!(
            panicked,
            Err(AttemptError::Exchange {
                error: ExchangeError::ClosedBeforeReply(_),
                ..
            })
        ),
        "{panicked:?}"
    );
    let read = client.send(&GET_STATUS).await;
    assert!(read.is_ok(), "served after the panic: {read:?}");
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[rstest]
#[case::at_the_limit(BODY_LIMIT, Some(BODY_LIMIT))]
#[case::one_byte_over(BODY_LIMIT + 1, None)]
#[tokio::test(start_paused = true)]
async fn a_request_body_is_read_up_to_the_body_limit(
    #[case] length: usize,
    #[case] read: Option<usize>,
) {
    let socket = TempSocket::new();
    let routes = Router::new().route(
        ECHO.as_str(),
        put(|body: Bytes| async move { body.len().to_string() }),
    );
    let server = served(api_with(routes), socket.path()).await;
    let request = Request::Put(ECHO, Body::toml(&"x".repeat(length)));
    let sent = Client::new(socket.path().clone()).send(&request).await;
    match (sent, read) {
        (Ok(reply), Some(read)) => assert_eq!(reply.body(), read.to_string().as_bytes()),
        (
            Err(AttemptError::Exchange {
                error: ExchangeError::Status { status, .. },
                ..
            }),
            None,
        ) => {
            assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        }
        (sent, read) => panic!("{sent:?} for {read:?}"),
    }
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[tokio::test(start_paused = true)]
async fn a_routes_tighter_body_limit_holds_under_the_servers() {
    let socket = TempSocket::new();
    let routes = Router::new().route(
        ECHO.as_str(),
        put(|body: Bytes| async move { body.len().to_string() }).layer(DefaultBodyLimit::max(63)),
    );
    let server = served(api_with(routes), socket.path()).await;
    let client = Client::new(socket.path().clone());
    let at_the_limit = client
        .send(&Request::Put(ECHO, Body::toml(&"x".repeat(63))))
        .await;
    assert_eq!(at_the_limit.expect("63 bytes").body(), b"63");
    let over = client
        .send(&Request::Put(ECHO, Body::toml(&"x".repeat(64))))
        .await;
    assert!(
        matches!(
            over,
            Err(AttemptError::Exchange {
                error: ExchangeError::Status {
                    status: StatusCode::PAYLOAD_TOO_LARGE,
                    ..
                },
                ..
            })
        ),
        "{over:?}"
    );
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[tokio::test(start_paused = true)]
async fn a_stale_socket_is_replaced() {
    let socket = TempSocket::new();
    drop(StdListener::bind(socket.path().as_path()).expect("a socket that ends"));
    assert!(socket.path().as_path().exists(), "the stale file");
    let server = served(api_with(Router::new()), socket.path()).await;
    let read = Client::new(socket.path().clone()).send(&GET_STATUS).await;
    assert!(read.is_ok(), "{read:?}");
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[tokio::test(start_paused = true)]
async fn a_socket_someone_listens_on_is_refused_and_kept() {
    let socket = TempSocket::new();
    let _other = StdListener::bind(socket.path().as_path()).expect("another instance");
    assert_eq!(
        refused(socket.path(), Access::Inherit).await,
        Some(ServeErrorKind::InUse)
    );
    assert!(socket.path().as_path().exists(), "its socket kept");
}

#[tokio::test(start_paused = true)]
async fn a_socket_whose_listen_queue_is_full_is_in_use() {
    let socket = TempSocket::new();
    let listener = UnixSocket::new_stream().expect("a socket");
    listener.bind(socket.path().as_path()).expect("binds");
    // A queue of none: the first connect waits in it, the next meets `EAGAIN` (ADR-207).
    let _listening = listener.listen(0).expect("listens");
    let _waiting = UnixStream::connect(socket.path().as_path())
        .await
        .expect("queued");
    assert_eq!(
        refused(socket.path(), Access::Inherit).await,
        Some(ServeErrorKind::InUse)
    );
}

#[tokio::test(start_paused = true)]
async fn a_file_that_is_no_socket_is_left_alone() {
    let socket = TempSocket::new();
    fs::write(socket.path().as_path(), "notes").expect("a file");
    assert_eq!(
        refused(socket.path(), Access::Inherit).await,
        Some(ServeErrorKind::NotASocket)
    );
    assert_eq!(
        fs::read_to_string(socket.path().as_path()).ok().as_deref(),
        Some("notes")
    );
}

#[tokio::test(start_paused = true)]
async fn the_socket_gets_its_mode_and_group() {
    let socket = TempSocket::new();
    let directory = socket.path().as_path().parent().expect("its directory");
    // The directory's own group, which the test's user may give its files.
    let gid = fs::metadata(directory).expect("the directory").gid();
    let access = Access::Set {
        mode: SocketMode::try_from(0o660).expect("a mode"),
        group: Some(Gid::try_from(gid).expect("a group")),
    };
    let listening = api_with(Router::new())
        .bind(socket.path(), access)
        .await
        .expect("binds");
    let metadata = fs::metadata(socket.path().as_path()).expect("the socket");
    assert_eq!(
        (metadata.permissions().mode() & 0o7777, metadata.gid()),
        (0o660, gid)
    );
    drop(listening);
    assert!(
        !socket.path().as_path().exists(),
        "removed with its listener"
    );
}

#[rstest]
#[case::owner_only(0o600)]
#[case::everyone(0o666)]
#[case::none(0)]
fn a_mode_of_read_and_write_bits_is_a_socket_mode(#[case] bits: u32) {
    assert!(SocketMode::try_from(bits).is_ok());
}

#[rstest]
#[case::execute(0o700)]
#[case::setuid(0o4660)]
#[case::sticky(0o1666)]
fn a_mode_with_another_bit_is_no_socket_mode(#[case] bits: u32) {
    assert_eq!(SocketMode::try_from(bits), Err(NotASocketMode { bits }));
}

#[test]
fn the_no_change_group_is_no_group() {
    assert_eq!(Gid::try_from(u32::MAX), Err(NoChangeGid));
    assert!(Gid::try_from(0).is_ok());
}

#[test]
fn serve_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<ServeErrorKind>(&[
        "socket-in-use",
        "not-a-socket",
        "socket-inspect",
        "remove-stale-socket",
        "bind",
        "socket-access",
    ]);
}

#[test]
fn access_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<NotASocketModeKind>(&["not-a-socket-mode"]);
    assert_text_forms::<NoChangeGidKind>(&["no-change-gid"]);
}

#[test]
fn server_faults_print_as_their_labels_and_parse_back() {
    assert_text_forms::<Fault>(&[
        "status-encode",
        "metrics-encode",
        "event-encode",
        "remove-socket",
        "serve",
    ]);
}
