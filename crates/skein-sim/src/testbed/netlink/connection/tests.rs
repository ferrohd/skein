// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a connection's task, closed or dropped, and of the sockets' names.

use std::future;

use strum::VariantArray as _;
use tokio::sync::oneshot::{self, error::TryRecvError};

use super::*;

/// A stand-in connection that runs until aborted, and the receiver that sees its task gone: its
/// sender goes with the task's future.
fn until_aborted() -> (Connection<()>, oneshot::Receiver<()>) {
    let (alive, gone) = oneshot::channel::<()>();
    let task = async move {
        let _alive = alive;
        future::pending::<()>().await;
    };
    (Connection::stand_in((), task), gone)
}

#[tokio::test]
async fn a_closed_connections_task_is_gone_once_close_returns() {
    let (connection, mut gone) = until_aborted();
    connection.close().await.expect("closed");
    assert_eq!(gone.try_recv(), Err(TryRecvError::Closed));
}

#[tokio::test]
async fn a_dropped_connections_task_goes_once_the_runtime_runs() {
    let (connection, mut gone) = until_aborted();
    drop(connection);
    // The drop only schedules the abort.
    tokio::task::yield_now().await;
    assert_eq!(gone.try_recv(), Err(TryRecvError::Closed));
}

#[tokio::test]
async fn a_connection_aborted_as_asked_is_closed_and_one_that_panicked_is_a_failed_task() {
    let aborted = tokio::spawn(future::pending::<()>());
    aborted.abort();
    assert!(closed(aborted.await).is_ok(), "aborted");
    assert!(closed(Ok(())).is_ok(), "ended by itself");
    let panicked = tokio::spawn(async { panic!("the connection panicked") }).await;
    assert!(closed(panicked).is_err_and(|e| e.is_panic()), "panicked");
}

#[test]
fn every_netlink_socket_reads_as_the_errors_name_it() {
    // Every variant, each text from a match without a `_` arm: a new variant does not compile here
    // until its text is pinned.
    for &socket in NetlinkSocket::VARIANTS {
        let text = match socket {
            NetlinkSocket::Generic => "generic netlink",
            NetlinkSocket::Route => "rtnetlink",
        };
        assert_eq!(socket.to_string(), text, "{socket:?}");
    }
}
