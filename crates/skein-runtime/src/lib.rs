// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the Skein daemons share (ADR-075 item 2, 07 §6.3): supervised tasks and their shutdown
//! (ADR-157, ADR-206). The watchdog gating, `sd_notify`, journald logging and `run()`
//! join with S3.01, the Unix-socket HTTP server and client and the Prometheus helpers with S3.01l.
//!
//! - [`Task`]: one supervised work, with its [`Stop`]; its end is kept once seen. A daemon's single
//!   job, or a work on a runtime of its own ([`Task::spawn_on`], skein-sim's recorders, ADR-157
//!   item 3).
//! - [`Supervisor`]: a daemon's long-lived tasks, each of which runs until the stop. The end of one
//!   before it is the daemon's failure ([`TaskEnd`]), and only while every one runs is the daemon
//!   [`Healthy`], the proof the watchdog's ping takes (ADR-192 item 1).
//!
//! No task runs detached (ADR-157 item 4): a dropped [`Task`] requests its stop, and a dropped
//! [`Supervisor`] aborts its tasks. Release builds unwind, so a panic in a task is its end, which
//! the supervisor reports (ADR-206).

mod stop;
mod supervisor;
mod task;

pub use stop::Stop;
pub use supervisor::{BoxError, Drained, Healthy, Supervisor, TaskEnd};
pub use task::{Ended, PanicMessage, Task, TaskName};
