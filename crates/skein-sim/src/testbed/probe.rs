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

/// Whether a [`Watch`] asks the kernel for backtraces (sysrq `l` and `w`).
const SYSRQ: bool = false;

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

/// The current thread's ID, from `/proc/thread-self` (`<pid>/task/<tid>`).
fn tid() -> Option<String> {
    let link = std::fs::read_link("/proc/thread-self").ok()?;
    link.file_name()?.to_str().map(str::to_owned)
}

/// A thread's `schedstat`: nanoseconds on a CPU, nanoseconds waiting for one, timeslices.
fn schedstat(tid: &str) -> String {
    std::fs::read_to_string(format!("/proc/self/task/{tid}/schedstat"))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// A thread's context switches, from its `status`.
fn switches(tid: &str) -> String {
    std::fs::read_to_string(format!("/proc/self/task/{tid}/status"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains("ctxt_switches"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Watches the current thread while it is in a call that may take seconds: another thread reads
/// its kernel stack every 50 ms (empty while it runs on a CPU), and asks the kernel for every CPU's
/// backtrace (sysrq `l`) and every blocked task's (sysrq `w`) at 0.5 s, 1.0 s, 1.5 s and 2.0 s.
/// Logged once dropped, with the thread's CPU time over the call.
pub(crate) struct Watch {
    stop: Option<std::sync::mpsc::Sender<()>>,
    watcher: Option<std::thread::JoinHandle<()>>,
}

/// Watches the current thread as `label` until the [`Watch`] is dropped.
pub(crate) fn watch(label: String) -> Watch {
    let Some(tid) = tid() else {
        return Watch {
            stop: None,
            watcher: None,
        };
    };
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let watcher = std::thread::Builder::new()
        .name("probe-watch".to_owned())
        .spawn(move || {
            let began = Instant::now();
            let t0 = t();
            let sched_before = schedstat(&tid);
            let switches_before = switches(&tid);
            let mut stacks: Vec<(String, u32)> = Vec::new();
            let mut samples = 0_u32;
            let mut empty = 0_u32;
            let mut sysrq = [
                (Duration::from_millis(500), "l"),
                (Duration::from_millis(1000), "w"),
                (Duration::from_millis(1500), "l"),
                (Duration::from_millis(2000), "w"),
            ]
            .into_iter()
            .peekable();
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                stopped.recv_timeout(Duration::from_millis(50))
            {
                if let Some(&(after, key)) = sysrq.peek()
                    && SYSRQ
                    && began.elapsed() >= after
                {
                    sysrq.next();
                    info!(label, key, t = t(), "probe: sysrq");
                    drop(std::fs::write("/proc/sysrq-trigger", key));
                }
                samples = samples.saturating_add(1);
                let stack = std::fs::read_to_string(format!("/proc/self/task/{tid}/stack"))
                    .unwrap_or_default();
                let frames: Vec<&str> = stack
                    .lines()
                    .filter_map(|line| line.split_whitespace().nth(1))
                    .map(|frame| frame.split('+').next().unwrap_or(frame))
                    .collect();
                if frames.is_empty() {
                    empty = empty.saturating_add(1);
                    continue;
                }
                let text = frames.join(" < ");
                match stacks.iter_mut().find(|(seen, _)| *seen == text) {
                    Some((_, count)) => *count = count.saturating_add(1),
                    None => stacks.push((text, 1)),
                }
            }
            info!(
                label,
                tid,
                t = t0,
                took_ms = began.elapsed().as_secs_f64() * 1000.0,
                samples,
                empty_on_cpu = empty,
                sched_before,
                sched_after = schedstat(&tid),
                switches_before,
                switches_after = switches(&tid),
                "probe: watched"
            );
            for (stack, count) in stacks {
                info!(label, count, stack, "probe: watched stack");
            }
        })
        .ok();
    Watch {
        stop: Some(stop),
        watcher,
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(watcher) = self.watcher.take() {
            drop(watcher.join());
        }
    }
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
        let watched = self
            .label
            .starts_with("genl")
            .then(|| watch(self.label.clone()));
        let began = Instant::now();
        drop(self.inner.take());
        let took = began.elapsed();
        drop(watched);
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
