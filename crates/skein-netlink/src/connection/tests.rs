// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a connection's task, closed or dropped, and of the sockets' names.

use std::future;
use std::panic::{self, AssertUnwindSafe};

use skein_common::testing::assert_text_forms;
use tokio::sync::oneshot::{self, error::TryRecvError};

use super::*;

/// A stand-in connection's task that runs until aborted, and the receiver that sees it gone: its
/// sender goes with the task's future.
fn until_aborted() -> (Task, oneshot::Receiver<()>) {
    let (alive, gone) = oneshot::channel::<()>();
    let work = async move {
        let _alive = alive;
        future::pending::<()>().await;
    };
    (Task::stand_in(work), gone)
}

#[tokio::test]
async fn a_closed_connections_task_is_gone_once_close_returns() {
    let (task, mut gone) = until_aborted();
    task.close().await;
    assert_eq!(gone.try_recv(), Err(TryRecvError::Closed));
}

#[tokio::test]
async fn a_dropped_connections_task_goes_once_the_runtime_runs() {
    let (task, mut gone) = until_aborted();
    drop(task);
    // The drop only schedules the abort.
    tokio::task::yield_now().await;
    assert_eq!(gone.try_recv(), Err(TryRecvError::Closed));
}

#[tokio::test]
async fn a_connection_aborted_as_asked_or_ended_by_itself_is_closed() {
    let aborted = tokio::spawn(future::pending::<()>());
    aborted.abort();
    closed(aborted.await);
    closed(Ok(()));
}

#[tokio::test]
async fn a_connection_that_panicked_resumes_its_panic_in_the_closer() {
    let panicked = tokio::spawn(async { panic::panic_any("the connection panicked") }).await;
    let resumed = panic::catch_unwind(AssertUnwindSafe(|| closed(panicked)))
        .expect_err("the connection's panic resumes");
    assert_eq!(
        resumed.downcast_ref::<&str>(),
        Some(&"the connection panicked")
    );
}

#[test]
fn every_netlink_socket_reads_as_the_errors_name_it_and_parses_back() {
    assert_text_forms::<NetlinkSocket>(&["generic netlink", "rtnetlink"]);
}
