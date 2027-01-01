// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of one attempt against a daemon's API on a socket in a temporary directory, on paused
//! time: what the server sees of each request, the reply, and each failure as its variant.

use std::collections::BTreeMap;
use std::os::unix::net::UnixListener as StdListener;

use axum::Router;
use axum::http::header::{ETAG, IF_MATCH, IF_NONE_MATCH};
use axum::http::{HeaderMap, Method as AxumMethod, StatusCode as AxumStatus};
use axum::routing::{get, post, put};
use rstest::rstest;
use skein_common::testing::{assert_text_forms, secs};
use skein_http::testing::tag;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixSocket};
use tokio::time::Instant;

use super::*;
use crate::Ended;
use crate::test_support::api_with;
use crate::testing::{TempSocket, served};

const STATE: ApiPath = ApiPath::new("/state");

/// What the server saw of a request: its method, `If-Match`, `If-None-Match`, `Content-Type` and
/// body, on a line.
async fn echo(method: AxumMethod, headers: HeaderMap, body: String) -> String {
    let header = |name| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("-")
            .to_owned()
    };
    format!(
        "{method} {} {} {} {body}",
        header(IF_MATCH),
        header(IF_NONE_MATCH),
        header(CONTENT_TYPE)
    )
}

/// A listener that accepts one connection, reads its request and then does `then` with it.
async fn accept_then<F, Fut>(listener: &UnixListener, then: F)
where
    F: FnOnce(UnixStream) -> Fut,
    Fut: Future<Output = ()>,
{
    let (mut stream, _peer) = listener.accept().await.expect("a connection");
    let mut buffer = [0; 1024];
    let _read = stream.read(&mut buffer).await;
    then(stream).await;
}

#[rstest]
#[case::a_get(Request::Get(STATE), "GET - - - ")]
#[case::a_put_of_json(
    Request::Put(STATE, Body::json(&[1]).expect("JSON")),
    "PUT - - application/json [1]"
)]
#[case::a_post_conditional_on_a_revision(
    Request::PostConditional {
        path: STATE,
        precondition: Precondition::of(Some(tag("9f86"))),
        body: Body::toml("[node]\n"),
    },
    "POST \"9f86\" - application/toml [node]\n"
)]
#[case::a_post_conditional_on_no_file(
    Request::PostConditional { path: STATE, precondition: Precondition::of(None), body: Body::EMPTY },
    "POST - * - "
)]
#[case::a_plain_post(Request::Post(STATE, Body::EMPTY), "POST - - - ")]
#[tokio::test(start_paused = true)]
async fn a_request_reaches_the_server_with_its_method_headers_and_body(
    #[case] request: Request,
    #[case] seen: &str,
) {
    let socket = TempSocket::new();
    let routes = Router::new().route(STATE.as_str(), get(echo).put(echo).post(echo));
    let server = served(api_with(routes), socket.path()).await;
    let reply = Client::new(socket.path().clone())
        .send(&request)
        .await
        .expect("a reply");
    assert_eq!(reply.body(), seen.as_bytes());
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[rstest]
#[case::none(&[], Ok(None))]
#[case::strong(&["\"9f86\""], Ok(Some(tag("9f86"))))]
#[case::weak(&["W/\"9f86\""], Err(ETagError::Weak))]
#[case::malformed(&["9f86"], Err(ETagError::Malformed))]
#[case::repeated(&["\"9f86\"", "\"9f87\""], Err(ETagError::Repeated))]
#[tokio::test(start_paused = true)]
async fn a_replys_etag_is_read_when_asked_a_strong_tag_or_an_error(
    #[case] fields: &'static [&'static str],
    #[case] etag: Result<Option<StrongETag>, ETagError>,
) {
    let socket = TempSocket::new();
    let routes = Router::new().route(
        STATE.as_str(),
        get(move || async move {
            let mut headers = HeaderMap::new();
            for &field in fields {
                headers.append(ETAG, HeaderValue::from_static(field));
            }
            (headers, "{}")
        }),
    );
    let server = served(api_with(routes), socket.path()).await;
    let sent = Client::new(socket.path().clone())
        .send(&Request::Get(STATE))
        .await;
    let read = match sent {
        Ok(reply) => reply.etag(),
        Err(error) => panic!("a reply of 2xx, whatever its ETag: {error:?}"),
    };
    assert_eq!(read, etag);
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[rstest]
#[case::a_stale_if_match(AxumStatus::PRECONDITION_FAILED, AttemptErrorKind::PreconditionFailed)]
#[case::unavailable(AxumStatus::SERVICE_UNAVAILABLE, AttemptErrorKind::Unavailable)]
#[case::not_found(AxumStatus::NOT_FOUND, AttemptErrorKind::Status)]
#[case::a_server_error(AxumStatus::INTERNAL_SERVER_ERROR, AttemptErrorKind::Status)]
#[tokio::test(start_paused = true)]
async fn a_reply_of_another_status_is_an_error_with_its_body(
    #[case] status: AxumStatus,
    #[case] kind: AttemptErrorKind,
) {
    let socket = TempSocket::new();
    let routes = Router::new().route(STATE.as_str(), post(move || async move { (status, "why") }));
    let server = served(api_with(routes), socket.path()).await;
    let error = Client::new(socket.path().clone())
        .send(&Request::Post(STATE, Body::EMPTY))
        .await
        .expect_err("not 2xx");
    let body = if let AttemptError::Exchange {
        error: ExchangeError::PreconditionFailed { body } | ExchangeError::Unavailable { body },
        ..
    } = &error
    {
        body
    } else if let AttemptError::Exchange {
        error: ExchangeError::Status { status: got, body },
        ..
    } = &error
    {
        assert_eq!(*got, status);
        body
    } else {
        panic!("not a status: {error:?}");
    };
    assert_eq!((error.kind(), &body[..]), (kind, &b"why"[..]));
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[tokio::test(start_paused = true)]
async fn an_exchange_times_out_after_ten_seconds() {
    let socket = TempSocket::new();
    let listener = UnixListener::bind(socket.path().as_path()).expect("binds");
    let mute = accept_then(&listener, |stream| async move {
        // Holds the connection open and never replies.
        let _held = stream;
        std::future::pending::<()>().await;
    });
    let start = Instant::now();
    let client = Client::new(socket.path().clone());
    let attempt = client.send(&Request::Get(STATE));
    let sent = tokio::select! {
        sent = attempt => sent,
        () = mute => unreachable!("the server never ends"),
    };
    assert!(
        matches!(
            sent,
            Err(AttemptError::Exchange {
                error: ExchangeError::Timeout,
                ..
            })
        ),
        "{sent:?}"
    );
    assert_eq!(start.elapsed(), secs(10.0));
}

#[tokio::test(start_paused = true)]
async fn a_server_that_closes_before_replying_fails_the_exchange_closed_before_reply() {
    let socket = TempSocket::new();
    let listener = UnixListener::bind(socket.path().as_path()).expect("binds");
    let close = accept_then(&listener, |stream| async move { drop(stream) });
    let client = Client::new(socket.path().clone());
    let request = Request::Put(STATE, Body::EMPTY);
    let (sent, ()) = tokio::join!(client.send(&request), close);
    assert!(
        matches!(
            sent,
            Err(AttemptError::Exchange {
                error: ExchangeError::ClosedBeforeReply(_),
                ..
            })
        ),
        "{sent:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_reply_cut_off_in_its_body_fails_the_exchange_closed_before_reply() {
    let socket = TempSocket::new();
    let listener = UnixListener::bind(socket.path().as_path()).expect("binds");
    let cut_off = accept_then(&listener, |mut stream| async move {
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{\"partial\"")
            .await
            .expect("the reply's start");
    });
    let client = Client::new(socket.path().clone());
    let request = Request::Get(STATE);
    let (sent, ()) = tokio::join!(client.send(&request), cut_off);
    assert!(
        matches!(
            sent,
            Err(AttemptError::Exchange {
                error: ExchangeError::ClosedBeforeReply(_),
                ..
            })
        ),
        "{sent:?}"
    );
}

#[rstest]
#[case::at_the_limit(BODY_LIMIT, Some(BODY_LIMIT))]
#[case::one_byte_over(BODY_LIMIT + 1, None)]
#[tokio::test(start_paused = true)]
async fn a_reply_body_is_read_up_to_the_body_limit(
    #[case] length: usize,
    #[case] read: Option<usize>,
) {
    let socket = TempSocket::new();
    let routes = Router::new().route(
        STATE.as_str(),
        get(move || async move { vec![b'x'; length] }),
    );
    let server = served(api_with(routes), socket.path()).await;
    let sent = Client::new(socket.path().clone())
        .send(&Request::Get(STATE))
        .await;
    match (sent, read) {
        (Ok(reply), Some(read)) => assert_eq!(reply.body().len(), read),
        (
            Err(AttemptError::Exchange {
                error: ExchangeError::TooLarge,
                ..
            }),
            None,
        ) => {}
        (sent, read) => panic!("{sent:?} for {read:?}"),
    }
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[tokio::test(start_paused = true)]
async fn a_socket_that_is_missing_or_refuses_fails_the_open() {
    let socket = TempSocket::new();
    let client = Client::new(socket.path().clone());
    let missing = client.open().await;
    assert!(
        matches!(missing, Err(OpenError::SocketMissing { .. })),
        "{missing:?}"
    );
    drop(StdListener::bind(socket.path().as_path()).expect("a socket that ends"));
    let refused = client.open().await;
    assert!(
        matches!(refused, Err(OpenError::Refused { .. })),
        "{refused:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_listener_whose_queue_is_full_fails_the_open_busy() {
    let socket = TempSocket::new();
    let listener = UnixSocket::new_stream().expect("a socket");
    listener.bind(socket.path().as_path()).expect("binds");
    // A queue of none: the first connect waits in it, the next meets `EAGAIN` (ADR-207).
    let _listening = listener.listen(0).expect("listens");
    let client = Client::new(socket.path().clone());
    let _waiting = client.open().await.expect("queued");
    let busy = client.open().await;
    assert!(matches!(busy, Err(OpenError::Busy { .. })), "{busy:?}");
}

#[rstest]
#[case::no_socket(io::ErrorKind::NotFound, OpenErrorKind::SocketMissing)]
#[case::nobody_listens(io::ErrorKind::ConnectionRefused, OpenErrorKind::Refused)]
#[case::a_full_listen_queue(io::ErrorKind::WouldBlock, OpenErrorKind::Busy)]
#[case::no_permission(io::ErrorKind::PermissionDenied, OpenErrorKind::Connect)]
fn a_failed_connect_is_told_by_its_errno(
    #[case] errno: io::ErrorKind,
    #[case] kind: OpenErrorKind,
) {
    let error = OpenError::connecting(PathBuf::from("/run/skein/radiod.sock"), errno.into());
    assert_eq!(error.kind(), kind);
}

#[tokio::test(start_paused = true)]
async fn a_body_that_is_not_the_json_expected_fails_to_decode() {
    let socket = TempSocket::new();
    let routes = Router::new().route(STATE.as_str(), put(|| async { "not json" }));
    let server = served(api_with(routes), socket.path()).await;
    let reply = Client::new(socket.path().clone())
        .send(&Request::Put(STATE, Body::EMPTY))
        .await
        .expect("a reply");
    let decoded = reply.json::<Vec<u8>>();
    assert!(
        decoded
            .as_ref()
            .is_err_and(|error| error.kind() == DecodeErrorKind::Decode),
        "{decoded:?}"
    );
    assert!(matches!(server.stop().await, Ended::Returned(Ok(()))));
}

#[test]
fn a_value_json_cannot_write_fails_to_encode() {
    let keys_that_are_no_strings = BTreeMap::from([((1, 2), 3)]);
    let encoded = Body::json(&keys_that_are_no_strings);
    assert!(
        encoded
            .as_ref()
            .is_err_and(|error| error.kind() == EncodeErrorKind::Encode),
        "{encoded:?}"
    );
}

#[rstest]
#[case::empty(Body::EMPTY, "Body::EMPTY")]
#[case::json(Body::json(&"hunter2").expect("JSON"), "Body(application/json, 9 bytes)")]
#[case::toml(
    Body::toml("passphrase = \"hunter2\"\n"),
    "Body(application/toml, 23 bytes)"
)]
fn a_bodys_debug_shows_its_type_and_length_only(#[case] body: Body, #[case] shown: &str) {
    assert_eq!(format!("{body:?}"), shown);
}

#[test]
fn an_attempt_is_a_send_future() {
    fn is_send<T: Send>(_: &T) {}
    let client = Client::new(TempSocket::new().path().clone());
    let request = Request::Get(STATE);
    is_send(&client.send(&request));
}

#[test]
fn attempt_open_and_exchange_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<AttemptErrorKind>(&[
        "socket-missing",
        "connection-refused",
        "socket-busy",
        "connect",
        "closed-before-reply",
        "transport",
        "timeout",
        "unavailable",
        "precondition-failed",
        "status",
        "body-too-large",
    ]);
    assert_text_forms::<OpenErrorKind>(&[
        "socket-missing",
        "connection-refused",
        "socket-busy",
        "connect",
    ]);
    assert_text_forms::<ExchangeErrorKind>(&[
        "closed-before-reply",
        "transport",
        "timeout",
        "unavailable",
        "precondition-failed",
        "status",
        "body-too-large",
    ]);
}

#[test]
fn each_phases_kind_is_the_attempts_kind_of_the_same_label() {
    for &kind in OpenErrorKind::VARIANTS {
        assert_eq!(
            <&str>::from(AttemptErrorKind::from(kind)),
            <&str>::from(kind)
        );
    }
    for &kind in ExchangeErrorKind::VARIANTS {
        assert_eq!(
            <&str>::from(AttemptErrorKind::from(kind)),
            <&str>::from(kind)
        );
    }
}

#[test]
fn body_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<EncodeErrorKind>(&["body-encode"]);
    assert_text_forms::<DecodeErrorKind>(&["body-decode"]);
}
