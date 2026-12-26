// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! PROBE (#540 items 1 and 2, throwaway, never merged): after the detach (PR A) and the teardown
//! (PR B), how long a power-off's netlink work holds the play loop's thread, and how long an EUD
//! event's request waits while another node's radios are released. Every line starts with `probe:`
//! and carries `t` (the run's time in seconds when it began) and the thread it ran on.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use tracing::info;

/// The run's t = 0, set by the play.
static START: OnceLock<Instant> = OnceLock::new();

/// Sets the run's t = 0.
pub(crate) fn set_start(start: Instant) {
    START.get_or_init(|| start);
}

/// The run's time of `at` in seconds; `NaN` before the play started.
pub(crate) fn t_of(at: Instant) -> f64 {
    START.get().map_or(f64::NAN, |start| {
        if at >= *start {
            at.duration_since(*start).as_secs_f64()
        } else {
            -start.duration_since(at).as_secs_f64()
        }
    })
}

/// The current thread's name.
fn thread() -> String {
    let current = std::thread::current();
    current.name().unwrap_or("unnamed").to_owned()
}

/// Logs `what` of `label`, which began at `began` and took until now.
pub(crate) fn took(label: &str, what: &str, began: Instant) {
    let took_ms = began.elapsed().as_secs_f64() * 1000.0;
    info!(
        label,
        what,
        t = t_of(began),
        took_ms,
        thread = thread(),
        "probe: took"
    );
}

/// `future`, whose longest poll is logged when it is dropped: the longest the task running it held
/// its thread at once (for a netlink connection, a request's sendmsg, which the kernel serves in
/// the caller's thread).
pub(crate) struct Probed<F> {
    label: String,
    inner: Option<Pin<Box<F>>>,
    began: Instant,
    polls: u64,
    max_poll: Duration,
    max_poll_at: Option<Instant>,
}

impl<F> Probed<F> {
    /// Probes `future` as `label`.
    pub(crate) fn new(label: String, future: F) -> Self {
        Self {
            label,
            inner: Some(Box::pin(future)),
            began: Instant::now(),
            polls: 0,
            max_poll: Duration::ZERO,
            max_poll_at: None,
        }
    }
}

impl<F: Future> Future for Probed<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let this = &mut *self;
        let Some(inner) = this.inner.as_mut() else {
            return Poll::Pending;
        };
        let began = Instant::now();
        let polled = inner.as_mut().poll(cx);
        let took = began.elapsed();
        this.polls = this.polls.saturating_add(1);
        if took > this.max_poll {
            this.max_poll = took;
            this.max_poll_at = Some(began);
        }
        polled
    }
}

impl<F> Drop for Probed<F> {
    fn drop(&mut self) {
        drop(self.inner.take());
        info!(
            label = self.label,
            t = t_of(self.began),
            polls = self.polls,
            max_poll_ms = self.max_poll.as_secs_f64() * 1000.0,
            max_poll_t = self.max_poll_at.map_or(f64::NAN, t_of),
            "probe: connection"
        );
    }
}
