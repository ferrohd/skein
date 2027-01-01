// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the Skein daemons share (ADR-075 item 2, 07 §6.3): a daemon's process around its main
//! loop, its supervised tasks and their shutdown, its watchdog and its logs (ADR-157, ADR-192,
//! ADR-206); its API on its Unix socket and its metrics (feature `server`), and its
//! requests to another daemon's API (feature `client`, ADR-184).
//!
//! - [`run`]: a daemon's `main`. Its logs go to the journal, one `current_thread` runtime runs it,
//!   SIGTERM or SIGINT stops it, every supervised task is drained, and its exit status says
//!   whether it stopped cleanly.
//! - [`Daemon`]: what the main loop holds of it: its [`Supervisor`], its [`Stop`] and its watchdog,
//!   which only the loop pings, and only while every task runs ([`Daemon::ping`], ADR-192 item 1).
//!   A ping that cannot be sent is logged and ends nothing (owner decision of 2027-01-01, #840):
//!   a transient failure costs one of two pings per `WatchdogSec=`, and a socket that stays broken
//!   is left to systemd's watchdog, which restarts at `WatchdogSec=` as an exit would. A task's
//!   end stays the daemon's failure.
//! - [`Task`]: one supervised work, with its [`Stop`]; its end is kept once seen. A daemon's single
//!   job, or a work on a runtime of its own ([`Task::spawn_on`], skein-sim's recorders, ADR-157
//!   item 3).
//! - [`Supervisor`]: a daemon's long-lived tasks, each of which runs until the stop. The end of one
//!   before it is the daemon's failure ([`TaskEnd`]), and only while every one runs may the
//!   watchdog be pinged.
//! - [`Notifier`]: the service manager's notices (`READY=1`, `STOPPING=1`, `WATCHDOG=1`) behind a
//!   port, [`SdNotify`] on the `sd-notify` crate.
//! - `Api` (feature `server`): `/status`, `/metrics`, `/events` and the daemon's own routes on its
//!   [`Service`]'s [`SocketPath`], with `MetricsBuilder`'s registry prefixed `skein_<service>_`.
//! - `Client` (feature `client`): one request per connection to a daemon's socket, opened then
//!   exchanged, each exchange at most `REQUEST_TIMEOUT`, sent again as ADR-184 item 4 and ADR-207
//!   say (`Client::send_retrying`).
//! - [`BODY_LIMIT`] and the built-in routes ([`STATUS`], [`METRICS`], [`EVENTS`]), which both ends
//!   name.
//!
//! No task runs detached (ADR-157 item 4): a dropped [`Task`] requests its stop, and a dropped
//! [`Supervisor`] aborts its tasks. Release builds unwind, so a panic in a task is its end, which
//! the supervisor reports and the daemon exits for (ADR-206).

#[cfg(feature = "client")]
mod client;
mod daemon;
mod http;
mod log;
#[cfg(feature = "server")]
mod metrics;
mod notify;
#[cfg(feature = "client")]
mod retry;
#[cfg(feature = "server")]
mod server;
mod service;
mod stop;
mod supervisor;
mod task;
#[cfg(test)]
mod test_support;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
mod watchdog;

#[cfg(feature = "client")]
pub use client::{
    AttemptError, AttemptErrorKind, Body, Client, DecodeError, DecodeErrorKind, EncodeError,
    EncodeErrorKind, ExchangeError, ExchangeErrorKind, OpenError, OpenErrorKind, Opened,
    REQUEST_TIMEOUT, Reply, Request, TransportError,
};
pub use http::{BODY_LIMIT, EVENTS, METRICS, STATUS};
#[cfg(feature = "client")]
pub use hyper::{Method, StatusCode};
#[cfg(feature = "server")]
pub use metrics::{
    Help, KindCounter, KindGauge, MetricName, Metrics, MetricsBuilder, TaskEndCounter,
};
#[cfg(feature = "client")]
pub use retry::{Never, NotRetried};
#[cfg(feature = "server")]
pub use server::{
    Access, Api, Gid, Listening, NoChangeGid, NoChangeGidKind, NotASocketMode, NotASocketModeKind,
    ServeError, ServeErrorKind, SocketMode,
};
pub use service::{Service, SocketPath, SocketPathError, SocketPathErrorKind};

pub use daemon::{Daemon, Exit, MainEnd, Outcome, Readied, run};
pub use notify::{Notice, Notifier, NotifyError, NotifyErrorKind, SdNotify};
pub use stop::Stop;
pub(crate) use supervisor::Healthy;
pub use supervisor::{Drained, Supervisor, TaskCause, TaskEnd, TaskEndKind};
pub use task::{Ended, PanicMessage, Task, TaskName};
pub use watchdog::{Pinged, WatchdogTimeout};
