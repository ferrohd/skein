// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a single supervised work: its end kept once seen, its stop, its drop, and a work on a
//! runtime of its own, on paused time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rstest::rstest;
use skein_common::testing::secs;
use tokio::runtime::{Builder, Handle};
use tokio::time::{Instant, sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::*;

const WORK: TaskName = TaskName::new("work");

#[tokio::test(start_paused = true)]
async fn a_works_end_is_kept_when_its_wait_is_dropped() {
    let start = Instant::now();
    let mut task = Task::<()>::spawn(WORK, async |_stop| {
        sleep(secs(2.0)).await;
        panic!("boom");
    });
    assert!(timeout(secs(1.0), task.ended()).await.is_err(), "not yet");
    let boom = Ended::Panicked(PanicMessage(Cow::Borrowed("boom")));
    assert_eq!(task.ended().await, &boom);
    assert_eq!(start.elapsed(), secs(2.0));
    assert_eq!(task.ended().await, &boom, "kept");
    assert_eq!(task.stop().await, boom);
}

#[tokio::test(start_paused = true)]
async fn stop_requests_the_works_stop_and_returns_its_value() {
    let start = Instant::now();
    let task = Task::spawn(WORK, async |stop: Stop| {
        stop.requested().await;
        sleep(secs(3.0)).await;
        7
    });
    sleep(secs(1.0)).await;
    assert_eq!(task.stop().await, Ended::Returned(7));
    assert_eq!(start.elapsed(), secs(4.0));
}

/// Sets its flag when dropped.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test(start_paused = true)]
async fn dropping_a_task_requests_its_works_stop() {
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stopped);
    let task = Task::spawn(WORK, async move |stop: Stop| {
        let _ended = Dropped(flag);
        stop.requested().await;
    });
    sleep(secs(1.0)).await;
    assert!(!stopped.load(Ordering::SeqCst), "runs until its stop");
    drop(task);
    sleep(secs(1.0)).await;
    assert!(stopped.load(Ordering::SeqCst), "ended at its stop");
    assert_eq!(Handle::current().metrics().num_alive_tasks(), 0);
}

#[rstest]
#[case::a_literal(|| panic!("boom"), "boom")]
#[case::a_formatted_message(|| panic!("{} rows", 7), "7 rows")]
#[case::a_payload_that_is_no_text(|| std::panic::panic_any(7_u8), "a panic whose payload is no text")]
#[tokio::test(start_paused = true)]
async fn a_panic_says_its_message(#[case] panics: fn(), #[case] expected: &str) {
    let task = Task::spawn(WORK, async move |_stop| panics());
    let Ended::Panicked(message) = task.stop().await else {
        panic!("the work panicked");
    };
    assert_eq!(message.as_str(), expected);
}

#[tokio::test(start_paused = true)]
async fn a_work_on_a_runtime_of_its_own_is_awaited_from_this_one() {
    // ADR-157 item 3's shape: a current_thread runtime on a thread of its own, which runs until
    // the work's task has ended; on paused time too, so the work's sleep takes none.
    let runtime = Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("a runtime");
    let handle = runtime.handle().clone();
    let done = CancellationToken::new();
    let thread = std::thread::spawn({
        let done = done.clone();
        move || runtime.block_on(done.cancelled())
    });
    let mut task = Task::spawn_on(&handle, WORK, async |_stop| {
        sleep(secs(1.0)).await;
        42
    });
    assert_eq!(task.ended().await, &Ended::Returned(42));
    done.cancel();
    thread.join().expect("the runtime's thread ends");
}

#[tokio::test(start_paused = true)]
async fn a_work_whose_runtime_shuts_down_first_ends_aborted() {
    let runtime = Builder::new_current_thread().build().expect("a runtime");
    let task = Task::<()>::spawn_on(runtime.handle(), WORK, async |stop: Stop| {
        stop.requested().await;
    });
    // A runtime is never dropped in async code (ADR-157 item 4).
    runtime.shutdown_background();
    assert_eq!(task.stop().await, Ended::Aborted);
}

#[rstest]
#[case::a_word("reader")]
#[case::words_and_digits("mesh24-reader")]
#[case::a_word_led_by_a_digit("24-reader")]
fn a_task_name_is_a_word_list(#[case] name: &'static str) {
    // The grammar itself is skein-common's `name::is_word_list`, tested there.
    assert_eq!(TaskName::new(name).as_str(), name);
}

#[test]
#[should_panic(expected = "a task name is lowercase words joined by '-'")]
fn a_task_name_made_at_run_time_is_checked_too() {
    let name = String::from("two words").leak();
    let _name = TaskName::new(name);
}
