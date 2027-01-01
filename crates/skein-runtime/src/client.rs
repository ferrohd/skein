// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A daemon's requests to another's API (07 §7, ADR-184 item 2): one request per connection on the
//! peer's Unix socket, with hyper's connection API and no pool. [`Client::open`] connects, and the
//! [`Opened`] connection carries one [`Request`] ([`Opened::exchange`]): the point at which a
//! request may reach its peer, which the retries tell apart (ADR-184 item 4, ADR-207). Each
//! exchange waits at most [`REQUEST_TIMEOUT`] and reads at most [`BODY_LIMIT`] of the reply.

use std::error::Error as StdError;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use headers::{ETag, HeaderMapExt as _};
use http_body_util::{BodyExt as _, Full, LengthLimitError, Limited};
use hyper::body::Bytes;
use hyper::header::{CONTENT_TYPE, HOST, HeaderValue};
use hyper::{Method, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use serde::Serialize;
use serde::de::DeserializeOwned;
use skein_common::api_path::ApiPath;
use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::net::UnixStream;

use crate::SocketPath;
use crate::entity_tag::{ETagError, StrongETag};
use crate::http::BODY_LIMIT;

/// How long an exchange waits for its reply: the peer's `WatchdogSec=10s`, after which it is being
/// restarted (ADR-184 item 4, 07 §8.1).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The `Host` of every request: a Unix socket has no host, and HTTP/1.1 requires the header.
const LOCALHOST: &str = "localhost";
/// The content type of a JSON body.
const JSON: &str = "application/json";
/// The content type of a TOML body.
const TOML: &str = "application/toml";

/// An error of reading a reply's body through [`Limited`]: its own, or hyper's.
type BoxError = Box<dyn StdError + Send + Sync>;

/// A request's body: none, JSON or TOML, with its content type. Its bytes are shared, so a retry
/// copies none, and its `Debug` shows their type and length only, as a body may hold a secret
/// (radiod's `PUT /passphrase`, S7.07).
#[derive(Clone)]
pub struct Body(BodyKind);

/// What a [`Body`] holds.
#[derive(Clone)]
enum BodyKind {
    Empty,
    Json(Bytes),
    Toml(Bytes),
}

impl Body {
    /// No body.
    pub const EMPTY: Self = Self(BodyKind::Empty);

    /// `value` as JSON.
    ///
    /// # Errors
    /// [`EncodeError`] if `value` cannot be written as JSON.
    pub fn json<T: Serialize>(value: &T) -> Result<Self, EncodeError> {
        serde_json::to_vec(value)
            .map(|json| Self(BodyKind::Json(Bytes::from(json))))
            .map_err(EncodeError)
    }

    /// `text` as TOML, which the server parses: `POST /apply`'s draft `node.toml` (ADR-182 item 2).
    #[must_use]
    pub fn toml(text: &str) -> Self {
        Self(BodyKind::Toml(Bytes::copy_from_slice(text.as_bytes())))
    }

    /// Its content type, if a body, and its bytes.
    fn parts(&self) -> (Option<&'static str>, Bytes) {
        match &self.0 {
            BodyKind::Empty => (None, Bytes::new()),
            BodyKind::Json(json) => (Some(JSON), json.clone()),
            BodyKind::Toml(toml) => (Some(TOML), toml.clone()),
        }
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            BodyKind::Empty => f.write_str("Body::EMPTY"),
            BodyKind::Json(json) => write!(f, "Body({JSON}, {} bytes)", json.len()),
            BodyKind::Toml(toml) => write!(f, "Body({TOML}, {} bytes)", toml.len()),
        }
    }
}

/// A request, its method among those ADR-184 item 4 and ADR-207 tell apart.
#[derive(Debug, Clone)]
pub enum Request {
    /// GET: repeatable.
    Get(ApiPath),
    /// PUT: repeatable.
    Put(ApiPath, Body),
    /// POST with `If-Match` (radiod's `/apply`, ADR-182 item 4), retried as a GET is. Safe only on
    /// a route whose server checks the tag and writes atomically against concurrent requests, so
    /// that a repeat after a lost or late reply gets 412 instead of running again (ADR-207: the
    /// first may still run when a timed-out one is sent again).
    PostIfMatch {
        /// The route.
        path: ApiPath,
        /// The revision the request is conditional on.
        if_match: StrongETag,
        /// The body.
        body: Body,
    },
    /// Any other POST, which may have run already when its reply is lost.
    Post(ApiPath, Body),
}

impl Request {
    /// Its route.
    #[must_use]
    pub const fn path(&self) -> ApiPath {
        match self {
            Self::Get(path)
            | Self::Put(path, _)
            | Self::PostIfMatch { path, .. }
            | Self::Post(path, _) => *path,
        }
    }

    /// Its method.
    #[must_use]
    pub const fn method(&self) -> &'static str {
        match self {
            Self::Get(_) => "GET",
            Self::Put(..) => "PUT",
            Self::PostIfMatch { .. } | Self::Post(..) => "POST",
        }
    }

    /// It as hyper's, with `Host`, its content type and its `If-Match`. Nothing here can fail: the
    /// route is a path hyper reads whole (`ApiPath`, a property test in `http`), and every header
    /// value is a literal or a typed header.
    fn to_http(&self) -> hyper::Request<Full<Bytes>> {
        let (method, body) = match self {
            Self::Get(_) => (Method::GET, &Body::EMPTY),
            Self::Put(_, body) => (Method::PUT, body),
            Self::PostIfMatch { body, .. } | Self::Post(_, body) => (Method::POST, body),
        };
        let (content_type, bytes) = body.parts();
        let mut request = hyper::Request::new(Full::new(bytes));
        *request.method_mut() = method;
        *request.uri_mut() = Uri::from_static(self.path().as_str());
        let headers = request.headers_mut();
        headers.insert(HOST, HeaderValue::from_static(LOCALHOST));
        if let Some(content_type) = content_type {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
        }
        if let Self::PostIfMatch { if_match, .. } = self {
            headers.typed_insert(if_match.if_match());
        }
        request
    }
}

/// A reply with a status of 2xx.
#[derive(Debug, Clone)]
pub struct Reply {
    etag: Option<StrongETag>,
    body: Bytes,
}

impl Reply {
    /// Its `ETag`, a strong tag: the revision a conditional request names next.
    #[must_use]
    pub const fn etag(&self) -> Option<&StrongETag> {
        self.etag.as_ref()
    }

    /// Its body's bytes.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Its body read as JSON.
    ///
    /// # Errors
    /// [`DecodeError`] if it is not a `T`.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, DecodeError> {
        serde_json::from_slice(&self.body).map_err(DecodeError)
    }
}

/// The client of a daemon's API, on its socket.
#[derive(Debug, Clone)]
pub struct Client {
    socket: SocketPath,
}

impl Client {
    /// The client of the API on `socket`.
    #[must_use]
    pub const fn new(socket: SocketPath) -> Self {
        Self { socket }
    }

    /// Its peer's socket.
    #[must_use]
    pub const fn socket(&self) -> &SocketPath {
        &self.socket
    }

    /// A connection to the peer, for one request. A Unix socket's connect does not wait: it
    /// succeeds, or fails at once with the errno that [`OpenError`] tells apart.
    ///
    /// # Errors
    /// [`OpenError`] with why the connection did not open; no request reached the peer.
    pub async fn open(&self) -> Result<Opened, OpenError> {
        let path = self.socket.as_path();
        UnixStream::connect(path)
            .await
            .map(|stream| Opened { stream })
            .map_err(|source| OpenError::connecting(path.to_owned(), source))
    }

    /// One attempt of `request`: a connection of its own, then the exchange on it.
    ///
    /// # Errors
    /// [`AttemptError`] with why the attempt got no reply of 2xx.
    pub async fn send(&self, request: &Request) -> Result<Reply, AttemptError> {
        Ok(self.open().await?.exchange(request).await?)
    }
}

/// A connection to a peer, which carries one request (ADR-184 item 2): the exchange consumes it.
#[derive(Debug)]
#[must_use = "a connection carries one request: exchange it"]
pub struct Opened {
    stream: UnixStream,
}

impl Opened {
    /// `request` on this connection, its reply awaited at most [`REQUEST_TIMEOUT`] and read up to
    /// [`BODY_LIMIT`]. The connection is driven in this task, so none is spawned (ADR-157 item 4).
    ///
    /// # Errors
    /// [`ExchangeError`] with why the exchange got no reply of 2xx; the request may have reached
    /// the peer.
    pub async fn exchange(self, request: &Request) -> Result<Reply, ExchangeError> {
        tokio::time::timeout(REQUEST_TIMEOUT, self.exchanged(request))
            .await
            .unwrap_or(Err(ExchangeError::Timeout))
    }

    async fn exchanged(self, request: &Request) -> Result<Reply, ExchangeError> {
        let request = request.to_http();
        // hyper 1.13.1's HTTP/1 handshake writes and reads nothing, so it does not fail; it is an
        // exchange's failure should that change.
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(TokioIo::new(self.stream))
                .await
                .map_err(ExchangeError::sending)?;
        let exchange = async move {
            sender.ready().await.map_err(ExchangeError::sending)?;
            let sent = sender.send_request(request).await;
            // One request per connection (ADR-184 item 2): the connection ends after this reply.
            drop(sender);
            let reply = sent.map_err(ExchangeError::sending)?;
            let (parts, body) = reply.into_parts();
            let body = Limited::new(body, BODY_LIMIT)
                .collect()
                .await
                .map_err(ExchangeError::reading)?
                .to_bytes();
            Ok((parts, body))
        };
        // Joined, not raced: the connection ends in the poll that ends the body, and a race
        // would lose the reply. The connection's own result is dropped: a connection that fails
        // fails the exchange too, whose error says how.
        let (_connection, exchanged) = tokio::join!(connection, exchange);
        let (parts, body) = exchanged?;
        match parts.status {
            status if status.is_success() => {
                let etag = match parts.headers.typed_try_get::<ETag>() {
                    Ok(None) => None,
                    Ok(Some(tag)) => {
                        Some(StrongETag::try_from(tag).map_err(ExchangeError::EntityTag)?)
                    }
                    // headers' `Error` says only that the value is invalid.
                    Err(_invalid) => return Err(ExchangeError::EntityTag(ETagError::Malformed)),
                };
                Ok(Reply { etag, body })
            }
            StatusCode::SERVICE_UNAVAILABLE => Err(ExchangeError::Unavailable { body }),
            StatusCode::PRECONDITION_FAILED => Err(ExchangeError::PreconditionFailed { body }),
            status => Err(ExchangeError::Status { status, body }),
        }
    }
}

/// Why a connection did not open: no request reached the peer.
#[derive(Debug, Error)]
pub enum OpenError {
    /// No socket: the peer has not started (`ENOENT`).
    #[error("no socket at {}", path.display())]
    SocketMissing {
        /// The socket.
        path: PathBuf,
        /// The connect's error.
        #[source]
        source: io::Error,
    },
    /// A socket nobody listens on: the peer ended (`ECONNREFUSED`).
    #[error("{} refuses connections", path.display())]
    Refused {
        /// The socket.
        path: PathBuf,
        /// The connect's error.
        #[source]
        source: io::Error,
    },
    /// A listener whose queue is full: it runs and does not accept (`EAGAIN`, ADR-207).
    #[error("{}'s listen queue is full", path.display())]
    Busy {
        /// The socket.
        path: PathBuf,
        /// The connect's error.
        #[source]
        source: io::Error,
    },
    /// Another connect failure (`EACCES`, …).
    #[error("connecting to {}", path.display())]
    Connect {
        /// The socket.
        path: PathBuf,
        /// The connect's error.
        #[source]
        source: io::Error,
    },
}

impl OpenError {
    /// The error of a connect to `path` that failed with `source`.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "io::ErrorKind is std's and grows; any other kind is another connect failure"
    )]
    pub(crate) fn connecting(path: PathBuf, source: io::Error) -> Self {
        match source.kind() {
            io::ErrorKind::NotFound => Self::SocketMissing { path, source },
            io::ErrorKind::ConnectionRefused => Self::Refused { path, source },
            io::ErrorKind::WouldBlock => Self::Busy { path, source },
            _ => Self::Connect { path, source },
        }
    }
}

/// Why an exchange got no reply of 2xx: the request may have reached the peer.
#[derive(Debug, Error)]
pub enum ExchangeError {
    /// The connection closed before the reply came, or cut it off in its body.
    #[error("the connection closed before the reply")]
    ClosedBeforeReply(#[source] TransportError),
    /// Another failure of the HTTP/1 exchange.
    #[error("the HTTP exchange failed")]
    Transport(#[source] TransportError),
    /// No reply within [`REQUEST_TIMEOUT`].
    #[error("no reply within {} s", REQUEST_TIMEOUT.as_secs())]
    Timeout,
    /// The peer answered 503: it runs and cannot serve yet.
    #[error("the service is unavailable (503)")]
    Unavailable {
        /// The reply's body.
        body: Bytes,
    },
    /// The peer answered 412: the request's `If-Match` is stale (ADR-182 item 4), and the caller
    /// reads the state again.
    #[error("the entity tag is stale (412)")]
    PreconditionFailed {
        /// The reply's body.
        body: Bytes,
    },
    /// Another status than 2xx, 412 or 503.
    #[error("the reply's status is {status}")]
    Status {
        /// The status.
        status: StatusCode,
        /// The reply's body, for the caller.
        body: Bytes,
    },
    /// The reply's body is longer than [`BODY_LIMIT`].
    #[error("the reply's body is over {BODY_LIMIT} bytes")]
    TooLarge,
    /// The reply's `ETag` is no strong entity tag.
    #[error("the reply's ETag")]
    EntityTag(#[source] ETagError),
}

impl ExchangeError {
    /// The error of sending a request, or of its handshake, that failed with `error`.
    fn sending(error: hyper::Error) -> Self {
        if error.is_incomplete_message() || error.is_canceled() || error.is_closed() {
            Self::ClosedBeforeReply(TransportError(Box::new(error)))
        } else {
            Self::Transport(TransportError(Box::new(error)))
        }
    }

    /// The error of reading a reply's body that failed with `error`, [`Limited`]'s or hyper's: a
    /// body cut off is one closed before the reply, as ADR-184 item 4 retries it.
    fn reading(error: BoxError) -> Self {
        if error.is::<LengthLimitError>() {
            return Self::TooLarge;
        }
        match error.downcast::<hyper::Error>() {
            Ok(error) if cut_off(&error) => Self::ClosedBeforeReply(TransportError(error)),
            Ok(error) => Self::Transport(TransportError(error)),
            Err(error) => Self::Transport(TransportError(error)),
        }
    }
}

/// Whether hyper's `error` cut a reply off: the connection ended before the reply's end, or in its
/// body, which hyper 1.13.1 reports as an error caused by `UnexpectedEof` (`proto/h1/decode.rs`).
fn cut_off(error: &hyper::Error) -> bool {
    error.is_incomplete_message()
        || error
            .source()
            .and_then(|cause| cause.downcast_ref::<io::Error>())
            .is_some_and(|cause| cause.kind() == io::ErrorKind::UnexpectedEof)
}

/// A failure of the HTTP/1 exchange, its cause kept as the source; hyper's types stay inside.
#[derive(Debug, Error)]
#[error(transparent)]
pub struct TransportError(BoxError);

/// Why an attempt got no reply of 2xx: its connection did not open, or its exchange failed.
#[derive(Debug, Error)]
pub enum AttemptError {
    /// The connection did not open.
    #[error(transparent)]
    Open(#[from] OpenError),
    /// The exchange failed.
    #[error(transparent)]
    Exchange(#[from] ExchangeError),
}

/// The kind of a client's failure, opening or exchanging: its label in logs and metrics, and what
/// the retries tell apart (ADR-184 item 4, ADR-207). [`OpenError`], [`ExchangeError`] and
/// [`AttemptError`] share it.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptErrorKind {
    /// [`OpenError::SocketMissing`].
    #[strum(to_string = "socket-missing")]
    SocketMissing,
    /// [`OpenError::Refused`].
    #[strum(to_string = "connection-refused")]
    Refused,
    /// [`OpenError::Busy`].
    #[strum(to_string = "socket-busy")]
    Busy,
    /// [`OpenError::Connect`].
    #[strum(to_string = "connect")]
    Connect,
    /// [`ExchangeError::ClosedBeforeReply`].
    #[strum(to_string = "closed-before-reply")]
    ClosedBeforeReply,
    /// [`ExchangeError::Transport`].
    #[strum(to_string = "transport")]
    Transport,
    /// [`ExchangeError::Timeout`].
    #[strum(to_string = "timeout")]
    Timeout,
    /// [`ExchangeError::Unavailable`].
    #[strum(to_string = "unavailable")]
    Unavailable,
    /// [`ExchangeError::PreconditionFailed`].
    #[strum(to_string = "precondition-failed")]
    PreconditionFailed,
    /// [`ExchangeError::Status`].
    #[strum(to_string = "status")]
    Status,
    /// [`ExchangeError::TooLarge`].
    #[strum(to_string = "body-too-large")]
    TooLarge,
    /// [`ExchangeError::EntityTag`].
    #[strum(to_string = "entity-tag")]
    EntityTag,
}

impl TextForm for AttemptErrorKind {
    const WHAT: &'static str = "attempt error";
}

impl HasKind for OpenError {
    type Kind = AttemptErrorKind;

    fn kind(&self) -> AttemptErrorKind {
        match self {
            Self::SocketMissing { .. } => AttemptErrorKind::SocketMissing,
            Self::Refused { .. } => AttemptErrorKind::Refused,
            Self::Busy { .. } => AttemptErrorKind::Busy,
            Self::Connect { .. } => AttemptErrorKind::Connect,
        }
    }
}

impl HasKind for ExchangeError {
    type Kind = AttemptErrorKind;

    fn kind(&self) -> AttemptErrorKind {
        match self {
            Self::ClosedBeforeReply(_) => AttemptErrorKind::ClosedBeforeReply,
            Self::Transport(_) => AttemptErrorKind::Transport,
            Self::Timeout => AttemptErrorKind::Timeout,
            Self::Unavailable { .. } => AttemptErrorKind::Unavailable,
            Self::PreconditionFailed { .. } => AttemptErrorKind::PreconditionFailed,
            Self::Status { .. } => AttemptErrorKind::Status,
            Self::TooLarge => AttemptErrorKind::TooLarge,
            Self::EntityTag(_) => AttemptErrorKind::EntityTag,
        }
    }
}

impl HasKind for AttemptError {
    type Kind = AttemptErrorKind;

    fn kind(&self) -> AttemptErrorKind {
        match self {
            Self::Open(error) => error.kind(),
            Self::Exchange(error) => error.kind(),
        }
    }
}

/// A value that could not be written as a JSON body.
#[derive(Debug, Error)]
#[error("writing the body as JSON")]
pub struct EncodeError(#[source] serde_json::Error);

/// A reply's body that is not the JSON expected.
#[derive(Debug, Error)]
#[error("reading the reply's JSON")]
pub struct DecodeError(#[source] serde_json::Error);

/// The kind of a body's failure, written or read: its label in logs.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyErrorKind {
    /// [`EncodeError`].
    #[strum(to_string = "body-encode")]
    Encode,
    /// [`DecodeError`].
    #[strum(to_string = "body-decode")]
    Decode,
}

impl TextForm for BodyErrorKind {
    const WHAT: &'static str = "body error";
}

impl HasKind for EncodeError {
    type Kind = BodyErrorKind;

    fn kind(&self) -> BodyErrorKind {
        BodyErrorKind::Encode
    }
}

impl HasKind for DecodeError {
    type Kind = BodyErrorKind;

    fn kind(&self) -> BodyErrorKind {
        BodyErrorKind::Decode
    }
}

#[cfg(test)]
mod tests;
