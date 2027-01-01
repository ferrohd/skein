// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A daemon's API on its Unix socket (07 §7, ADR-184 item 1): `GET /status` from a `watch` snapshot,
//! `GET /metrics` from its registry, `GET /events` as SSE from a `broadcast` channel (ADR-175
//! item 5), and the daemon's own routes, each request body at most [`BODY_LIMIT`]. [`Api`] is
//! built, [`Listening`] bound, then served until the stop, at which every event stream ends and
//! every connection is drained (ADR-206 item 5); an aborted server ends them too, so no
//! connection task outlives the server (ADR-157 item 4).

use std::convert::Infallible;
use std::fs::{self, Permissions};
use std::future;
use std::io;
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _, lchown};
use std::path::{Path, PathBuf};

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use futures::{Stream, StreamExt as _};
use serde::Serialize;
use skein_common::error::{ErrorChain, HasKind, is_kind};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tracing::{error, warn};

use crate::http::{BODY_LIMIT, EVENTS, METRICS, STATUS};
use crate::metrics::Metrics;
use crate::{SocketPath, Stop};

/// The content type of `/metrics`: OpenMetrics text (ADR-184 item 3).
const OPENMETRICS: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";
/// The content type of `/status`.
const JSON: &str = "application/json";

/// A daemon's API, built: its routes, not yet on a socket. Only a bound one ([`Listening`]) can be
/// served:
///
/// ```compile_fail,E0599
/// async fn serve_unbound(api: skein_runtime::Api, stop: skein_runtime::Stop) {
///     api.serve(stop).await;
/// }
/// ```
#[derive(Debug)]
#[must_use = "an API serves nothing until it is bound and served"]
pub struct Api {
    router: Router,
    /// Cancelled at the server's stop or abort: every event stream ends, and axum shuts down.
    shutdown: CancellationToken,
}

impl Api {
    /// `GET /status`, the latest of `status` as JSON, and `GET /metrics`, `metrics`'s text.
    pub fn new<S>(status: watch::Receiver<S>, metrics: Metrics) -> Self
    where
        S: Serialize + Send + Sync + 'static,
    {
        let router = Router::new()
            .route(
                STATUS.as_str(),
                get(move || future::ready(status_reply(&status))),
            )
            .route(
                METRICS.as_str(),
                get(move || future::ready(metrics_reply(&metrics))),
            );
        Self {
            router,
            shutdown: CancellationToken::new(),
        }
    }

    /// `GET /events`: each of `events` sent after the connection, as a JSON `data:` line. A
    /// stream that lags behind the channel ends, and its client reads the snapshot again
    /// (ADR-184 item 4); every stream ends at the server's stop.
    pub fn events<E>(mut self, events: broadcast::Sender<E>) -> Self
    where
        E: Serialize + Clone + Send + 'static,
    {
        let shutdown = self.shutdown.clone();
        self.router = self.router.route(
            EVENTS.as_str(),
            get(move || {
                let stream = event_stream(events.subscribe(), shutdown.clone());
                future::ready(Sse::new(stream))
            }),
        );
        self
    }

    /// The daemon's own routes beside the built-in ones (axum stays in skein-runtime and the
    /// shells, ADR-184 item 1).
    ///
    /// # Panics
    /// If one of them is `/status`, `/metrics` or `/events`, as axum's `Router::merge` does on
    /// overlapping routes: a daemon's router test sees it.
    pub fn routes(mut self, routes: Router) -> Self {
        self.router = self.router.merge(routes);
        self
    }

    /// Binds `socket`, replacing a stale socket file, with `access`.
    ///
    /// # Errors
    /// [`ServeError::InUse`] if a process listens on it, [`ServeError::NotASocket`] if the path
    /// is another file (left alone), or the error of looking at it, removing a stale socket,
    /// binding or setting the access.
    pub async fn bind(self, socket: &SocketPath, access: Access) -> Result<Listening, ServeError> {
        let path = socket.as_path();
        clear_stale(path).await?;
        let listener = UnixListener::bind(path).map_err(|source| ServeError::Bind {
            path: path.to_owned(),
            source,
        })?;
        let file = SocketFile(path.to_owned());
        access.apply(path)?;
        Ok(Listening {
            listener,
            router: self.router.layer(DefaultBodyLimit::max(BODY_LIMIT)),
            shutdown: self.shutdown,
            file,
        })
    }
}

/// `/status`: the snapshot as JSON, serialised before the reply, so no lock of the `watch` is
/// held across an await. Not axum's `Json`, which answers 500 without a log.
fn status_reply<S: Serialize>(status: &watch::Receiver<S>) -> Response {
    match serde_json::to_vec(&*status.borrow()) {
        Ok(body) => ([(CONTENT_TYPE, JSON)], body).into_response(),
        Err(error) => {
            error!(kind = %Fault::StatusEncode, error = %ErrorChain(&error), "the status cannot be written");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `/metrics`: the registry's OpenMetrics text.
fn metrics_reply(metrics: &Metrics) -> Response {
    match metrics.text() {
        Ok(text) => ([(CONTENT_TYPE, OPENMETRICS)], text).into_response(),
        Err(error) => {
            error!(kind = %Fault::MetricsEncode, error = %ErrorChain(&error), "the metrics cannot be written");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The events of `receiver` as SSE, until it lags or closes, an event cannot be written, or `end`
/// is cancelled.
fn event_stream<E>(
    receiver: broadcast::Receiver<E>,
    end: CancellationToken,
) -> impl Stream<Item = Result<Event, Infallible>>
where
    E: Serialize + Clone + Send + 'static,
{
    futures::stream::unfold(receiver, |mut receiver| async move {
        match receiver.recv().await {
            Ok(event) => match Event::default().json_data(event) {
                Ok(event) => Some((Ok(event), receiver)),
                Err(error) => {
                    error!(
                        kind = %Fault::EventEncode,
                        error = %ErrorChain(&error),
                        "an event cannot be written: its stream ends"
                    );
                    None
                }
            },
            Err(RecvError::Lagged(_) | RecvError::Closed) => None,
        }
    })
    .take_until(end.cancelled_owned())
}

/// Leaves `path` free to bind: nothing there, or a stale socket of a process that ended, which it
/// removes. A socket someone listens on, or a file that is no socket, is left alone.
async fn clear_stale(path: &Path) -> Result<(), ServeError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(ServeError::Inspect {
                path: path.to_owned(),
                source,
            });
        }
    };
    if !metadata.file_type().is_socket() {
        return Err(ServeError::NotASocket {
            path: path.to_owned(),
        });
    }
    match UnixStream::connect(path).await {
        Ok(_listened) => Err(ServeError::InUse {
            path: path.to_owned(),
        }),
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => remove_stale(path),
        // Removed since it was looked at: the path is free.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        // A full listen queue is a listener too (ADR-207).
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Err(ServeError::InUse {
            path: path.to_owned(),
        }),
        Err(source) => Err(ServeError::Inspect {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Removes the stale socket at `path`; one removed since it was looked at leaves the path free.
fn remove_stale(path: &Path) -> Result<(), ServeError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(ServeError::RemoveStale {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Who may connect to a daemon's socket: the unit's values (#659, S7.01).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// As the process's umask leaves it (the unit's `UMask=`).
    Inherit,
    /// This mode, and this group if one.
    Set {
        /// The socket file's permissions.
        mode: SocketMode,
        /// Its group.
        group: Option<Gid>,
    },
}

impl Access {
    /// Gives the socket at `path` this access, once bound under the umask: a restrictive unit's
    /// `UMask=` leaves no window (#659, S7.01). The group first, so the mode never grants access to
    /// the group the socket was created with.
    fn apply(self, path: &Path) -> Result<(), ServeError> {
        let access = |source| ServeError::Access {
            path: path.to_owned(),
            source,
        };
        match self {
            Self::Inherit => Ok(()),
            Self::Set { mode, group } => {
                if let Some(group) = group {
                    lchown(path, None, Some(group.0)).map_err(access)?;
                }
                fs::set_permissions(path, Permissions::from_mode(mode.0)).map_err(access)
            }
        }
    }
}

/// A socket file's permissions: read and write for its owner, its group and others, nothing
/// else. Connecting needs write; execute, setuid, setgid and sticky mean nothing on a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketMode(u32);

impl SocketMode {
    /// The bits a socket's mode may hold: `0o666`.
    const ALLOWED: u32 = 0o666;
}

impl TryFrom<u32> for SocketMode {
    type Error = NotASocketMode;

    fn try_from(bits: u32) -> Result<Self, NotASocketMode> {
        if bits & !Self::ALLOWED == 0 {
            Ok(Self(bits))
        } else {
            Err(NotASocketMode { bits })
        }
    }
}

/// A group's ID, for a socket's group. Not `u32::MAX`, which `chown(2)` reads as "no change".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gid(u32);

impl TryFrom<u32> for Gid {
    type Error = NoChangeGid;

    fn try_from(raw: u32) -> Result<Self, NoChangeGid> {
        if raw == u32::MAX {
            Err(NoChangeGid)
        } else {
            Ok(Self(raw))
        }
    }
}

/// A mode with a bit outside `0o666`, which is no [`SocketMode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the socket mode {bits:#o} has bits outside 0o666")]
pub struct NotASocketMode {
    bits: u32,
}

/// The kind of a [`NotASocketMode`]: its label in logs.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotASocketModeKind {
    /// [`NotASocketMode`].
    #[strum(to_string = "not-a-socket-mode")]
    NotASocketMode,
}

impl TextForm for NotASocketModeKind {
    const WHAT: &'static str = "socket mode error";
}

impl HasKind for NotASocketMode {
    type Kind = NotASocketModeKind;

    fn kind(&self) -> NotASocketModeKind {
        NotASocketModeKind::NotASocketMode
    }
}

/// `u32::MAX`, which `chown(2)` reads as "no change", as a group: no [`Gid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the group {} is chown(2)'s \"no change\"", u32::MAX)]
pub struct NoChangeGid;

/// The kind of a [`NoChangeGid`]: its label in logs.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoChangeGidKind {
    /// [`NoChangeGid`].
    #[strum(to_string = "no-change-gid")]
    NoChangeGid,
}

impl TextForm for NoChangeGidKind {
    const WHAT: &'static str = "group error";
}

impl HasKind for NoChangeGid {
    type Kind = NoChangeGidKind;

    fn kind(&self) -> NoChangeGidKind {
        NoChangeGidKind::NoChangeGid
    }
}

/// A daemon's API on its socket, not yet served.
#[derive(Debug)]
#[must_use = "a bound API answers nothing until it is served"]
pub struct Listening {
    listener: UnixListener,
    router: Router,
    shutdown: CancellationToken,
    file: SocketFile,
}

impl Listening {
    /// Serves the API until `stop`: every event stream then ends, every connection is drained,
    /// and the socket file is removed. axum waits for each connection task before it returns, so
    /// none is left. Aborted before the stop, it shuts down as at the stop: its streams end, axum's
    /// signal task and connections drain, and its socket file is removed.
    ///
    /// # Errors
    /// None: the `Result` is a supervised task's signature.
    pub async fn serve(self, stop: Stop) -> Result<(), Infallible> {
        let Self {
            listener,
            router,
            shutdown,
            file,
        } = self;
        let _on_abort = shutdown.clone().drop_guard();
        let signal = async move {
            if shutdown
                .run_until_cancelled(stop.requested())
                .await
                .is_some()
            {
                shutdown.cancel();
            }
        };
        let served = axum::serve(listener, router)
            .with_graceful_shutdown(signal)
            .await;
        drop(file);
        // axum 0.8.9's serve future always returns `Ok` (src/serve/mod.rs: its accept loop logs
        // and retries every error), so this is logged rather than returned.
        if let Err(error) = served {
            error!(kind = %Fault::Serve, error = %ErrorChain(&error), "the server failed");
        }
        Ok(())
    }
}

/// The socket file a server bound, removed when the server ends.
#[derive(Debug)]
struct SocketFile(PathBuf);

impl Drop for SocketFile {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            warn!(
                kind = %Fault::RemoveSocket,
                path = %self.0.display(),
                error = %ErrorChain(&error),
                "the socket file stays"
            );
        }
    }
}

/// A failure the server logs, not returns: its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Fault {
    /// `/status` could not be written as JSON: answered 500.
    #[strum(to_string = "status-encode")]
    StatusEncode,
    /// `/metrics` could not be written: answered 500.
    #[strum(to_string = "metrics-encode")]
    MetricsEncode,
    /// An event could not be written as JSON: its stream ends.
    #[strum(to_string = "event-encode")]
    EventEncode,
    /// The socket file could not be removed at the end.
    #[strum(to_string = "remove-socket")]
    RemoveSocket,
    /// axum's server returned an error, which 0.8.9 never does.
    #[strum(to_string = "serve")]
    Serve,
}

impl TextForm for Fault {
    const WHAT: &'static str = "server fault";
}

const _: () = is_kind::<Fault>();

/// Why a daemon's API could not be bound.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(ServeErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`ServeError`], without its path: its label in logs and metrics."
)]
pub enum ServeError {
    /// A process listens on the socket: another instance.
    #[error("a process listens on {}", path.display())]
    #[strum_discriminants(strum(to_string = "socket-in-use"))]
    InUse {
        /// The socket.
        path: PathBuf,
    },
    /// The path is a file that is no socket, which is left alone.
    #[error("{} is no socket", path.display())]
    #[strum_discriminants(strum(to_string = "not-a-socket"))]
    NotASocket {
        /// The path.
        path: PathBuf,
    },
    /// The path could not be looked at.
    #[error("looking at {}", path.display())]
    #[strum_discriminants(strum(to_string = "socket-inspect"))]
    Inspect {
        /// The path.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A stale socket could not be removed.
    #[error("removing the stale socket {}", path.display())]
    #[strum_discriminants(strum(to_string = "remove-stale-socket"))]
    RemoveStale {
        /// The socket.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The socket could not be bound.
    #[error("binding {}", path.display())]
    #[strum_discriminants(strum(to_string = "bind"))]
    Bind {
        /// The socket.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The socket's access could not be set.
    #[error("setting the access of {}", path.display())]
    #[strum_discriminants(strum(to_string = "socket-access"))]
    Access {
        /// The socket.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

impl TextForm for ServeErrorKind {
    const WHAT: &'static str = "serve error";
}

impl HasKind for ServeError {
    type Kind = ServeErrorKind;

    fn kind(&self) -> ServeErrorKind {
        self.into()
    }
}

#[cfg(test)]
mod tests;
