// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of work in a namespace: on a thread of its own, never in a namespace not entered.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rstest::rstest;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::ports::Entrances;

#[tokio::test]
async fn work_runs_on_a_thread_of_its_own_and_a_panic_there_is_a_failed_task() {
    let (name, thread) = on_own_thread("netns skein-3".to_owned(), || {
        let thread = std::thread::current();
        Ok::<_, ThreadError>((thread.name().map(str::to_owned), thread.id()))
    })
    .await
    .expect("ran");
    assert_eq!(name.as_deref(), Some("netns skein-3"));
    assert_ne!(thread, std::thread::current().id());

    let panicked = on_own_thread("netns skein-4".to_owned(), || -> Result<(), ThreadError> {
        panic!("the namespace's thread panicked")
    })
    .await;
    let Err(failed) = panicked else {
        panic!("the panic is the task's failure");
    };
    assert!(matches!(failed, ThreadError::Task(_)), "{failed:?}");
    assert_eq!(failed.to_string(), "the task doing it failed");
    assert_eq!(failed.kind(), "task");
}

#[rstest]
// Entering one that can be needs CAP_SYS_ADMIN: the VM tests do (vm-sim-testbed).
#[case::a_namespace_the_testbed_does_not_hold(Netns::Node(node_id(3)), "netns-not-held")]
#[case::a_descriptor_that_is_no_namespaces(Netns::Eud(node_id(4)), "enter-namespace")]
#[tokio::test]
async fn a_namespace_that_cannot_be_entered_is_named_and_the_work_never_runs(
    #[case] netns: Netns,
    #[case] kind: &str,
) {
    let held = [NetnsFd::fake(Netns::Eud(node_id(4)))];
    let entrances = Entrances::of(&held);
    let ran = Arc::new(AtomicBool::new(false));
    let worked = Arc::clone(&ran);
    // The namespace each failure names, if it names one, and its label.
    let entered = match entrances.get(netns) {
        Ok(entrance) => in_netns(entrance, move |_| {
            worked.store(true, Ordering::SeqCst);
            Ok::<_, EnterError>(())
        })
        .await
        .map_err(|e| match &e {
            EnterError::Enter { netns, .. } => (Some(*netns), e.kind()),
            EnterError::Thread(_) => (None, e.kind()),
        }),
        Err(not_held) => Err((Some(not_held.0), not_held.kind())),
    };
    assert_eq!(entered, Err((Some(netns), kind)));
    assert!(!ran.load(Ordering::SeqCst));
}
