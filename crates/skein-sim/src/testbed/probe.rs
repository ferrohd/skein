// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! PROBE (#539, throwaway, never merged): timings of a node's power steps and of the calls under
//! them, to find what holds up the play loop for ~2.65 s in `sim-power`. Every line starts with
//! `probe:` and carries `t` (the run's time in seconds when it began) and the thread it ran on.

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use tracing::info;

/// The run's t = 0, set by the play.
static START: OnceLock<Instant> = OnceLock::new();

/// A poll longer than this is logged.
const LONG_POLL: Duration = Duration::from_millis(20);

/// Sets the run's t = 0.
pub(crate) fn set_start(start: Instant) {
    // Set once per process: one play per run.
    START.get_or_init(|| start);
}

/// The run's time of `at` in seconds; negative before t = 0, `NaN` before the play started.
pub(crate) fn t_of(at: Instant) -> f64 {
    START.get().map_or(f64::NAN, |start| {
        if at >= *start {
            at.duration_since(*start).as_secs_f64()
        } else {
            -start.duration_since(at).as_secs_f64()
        }
    })
}

/// The run's time now, in seconds.
pub(crate) fn t() -> f64 {
    t_of(Instant::now())
}

/// The current thread's name.
pub(crate) fn thread() -> String {
    let current = std::thread::current();
    current.name().unwrap_or("unnamed").to_owned()
}

/// PROBE (#540): writes `text` into the kernel's log, so its timestamp lines up with the kernel's own
/// lines (batman-adv's, `unregister_netdevice`'s) and the trace's.
pub(crate) fn kmsg(text: &str) {
    drop(std::fs::write(
        "/dev/kmsg",
        format!("skein-sim probe: {text} t={:.6}\n", t()),
    ));
}

/// PROBE (#540): what a clear does to a node's mesh interfaces before its radios are released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Detach {
    /// Nothing, as today.
    Nothing,
    /// `bat0` deleted.
    DeleteBat0,
    /// `mesh24` and `mesh5` taken out of `bat0` (`ip link set … nomaster`).
    NoMaster,
    /// `mesh24` and `mesh5` brought down, still in `bat0`.
    #[expect(dead_code, reason = "run A's variant (node 4), kept for a rerun")]
    Down,
}

impl Detach {
    /// The variant of the clear of `node` in `sim-power`, run B: node 7 as today (the control).
    pub(crate) const fn of(node: u8) -> Self {
        match node {
            1 => Self::NoMaster,
            4 => Self::DeleteBat0,
            _ => Self::Nothing,
        }
    }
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

/// `future`, whose polls longer than [`LONG_POLL`] are logged, and whose drop is timed and logged:
/// the time a poll or the drop held the thread it ran on.
pub(crate) struct Probed<F> {
    label: String,
    log_drop: bool,
    inner: Option<Pin<Box<F>>>,
    polls: u64,
    max_poll: Duration,
}

impl<F> Probed<F> {
    /// Probes `future` as `label`; its drop is logged if `log_drop`, else only if it took more than
    /// [`LONG_POLL`].
    pub(crate) fn new(label: String, log_drop: bool, future: F) -> Self {
        Self {
            label,
            log_drop,
            inner: Some(Box::pin(future)),
            polls: 0,
            max_poll: Duration::ZERO,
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
        this.max_poll = this.max_poll.max(took);
        if took > LONG_POLL {
            info!(
                label = this.label,
                t = t_of(began),
                t_end = t(),
                took_ms = took.as_secs_f64() * 1000.0,
                thread = thread(),
                "probe: long poll"
            );
        }
        polled
    }
}

impl<F> Drop for Probed<F> {
    fn drop(&mut self) {
        let began = Instant::now();
        drop(self.inner.take());
        let took = began.elapsed();
        if self.log_drop || took > LONG_POLL {
            info!(
                label = self.label,
                t = t_of(began),
                t_end = t(),
                took_ms = took.as_secs_f64() * 1000.0,
                polls = self.polls,
                max_poll_ms = self.max_poll.as_secs_f64() * 1000.0,
                thread = thread(),
                "probe: dropped"
            );
        }
    }
}
