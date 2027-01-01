// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the Skein daemons share (ADR-075 item 2, 07 §6.3): a daemon's process around its main
//! loop, its supervised tasks and their shutdown, its watchdog and its logs (ADR-157, ADR-192,
//! ADR-206). The Unix-socket HTTP server and client and the Prometheus helpers join
//! with S3.01l.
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
//!
//! No task runs detached (ADR-157 item 4): a dropped [`Task`] requests its stop, and a dropped
//! [`Supervisor`] aborts its tasks. Release builds unwind, so a panic in a task is its end, which
//! the supervisor reports and the daemon exits for (ADR-206).

mod daemon;
mod log;
mod notify;
mod stop;
mod supervisor;
mod task;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
mod watchdog;

pub use daemon::{Daemon, Exit, MainEnd, Outcome, run};
pub use notify::{Notice, Notifier, NotifyError, NotifyErrorKind, SdNotify};
pub use stop::Stop;
pub(crate) use supervisor::Healthy;
pub use supervisor::{Drained, Supervisor, TaskEnd, TaskEndKind};
pub use task::{Ended, PanicMessage, Task, TaskName};
pub use watchdog::{Pinged, WatchdogTimeout};
