// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! [`Task`]: one supervised work, its stop and its end; [`TaskName`] and [`PanicMessage`], which
//! say which task ended and why.

use std::any::Any;
use std::borrow::Cow;
use std::fmt;
use std::future::Future;

use tokio::runtime::Handle;
use tokio::task::{JoinError, JoinHandle};
use tokio_util::sync::{CancellationToken, DropGuard};
use tracing::Instrument as _;

use crate::Stop;

/// A task's name, for its tracing span (`task{name=…}`) and for the report of its end: lowercase
/// words of letters and digits, each starting with a letter, joined by single `-`s. A literal,
/// checked at compile time in a constant, so no name is made at run time:
///
/// ```compile_fail,E0080
/// use skein_runtime::TaskName;
/// const BAD: TaskName = TaskName::new("two words");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskName(&'static str);

impl TaskName {
    /// The name `name`.
    ///
    /// # Panics
    /// If `name` is no task name (see the type): in a constant, at compile time; else at the
    /// caller's line.
    #[must_use]
    #[track_caller]
    pub const fn new(name: &'static str) -> Self {
        assert!(
            is_task_name(name.as_bytes()),
            "a task name is lowercase words joined by '-'"
        );
        Self(name)
    }

    /// The name's text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }

    /// The tracing span a task of this name runs in.
    pub(crate) fn span(self) -> tracing::Span {
        tracing::info_span!("task", name = self.0)
    }
}

/// Whether `bytes` is a task name: one word, then any more each after a `-`.
const fn is_task_name(bytes: &[u8]) -> bool {
    match word(bytes) {
        Some([]) => true,
        Some([b'-', rest @ ..]) => is_task_name(rest),
        Some(_) | None => false,
    }
}

/// What follows the word at the start of `bytes` (a lowercase letter, then lowercase letters and
/// digits), or none without one.
const fn word(bytes: &[u8]) -> Option<&[u8]> {
    match bytes {
        [b'a'..=b'z', rest @ ..] => Some(letters_and_digits(rest)),
        _ => None,
    }
}

/// What follows the lowercase letters and digits at the start of `bytes`.
const fn letters_and_digits(bytes: &[u8]) -> &[u8] {
    match bytes {
        [b'a'..=b'z' | b'0'..=b'9', rest @ ..] => letters_and_digits(rest),
        _ => bytes,
    }
}

impl fmt::Display for TaskName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// What a panic said: its payload's text, as `panic!` makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanicMessage(Cow<'static, str>);

impl PanicMessage {
    /// What a panic says whose payload is no text (`panic_any` with another type): the message of
    /// its task's end, and the `payload` of the panic hook's line.
    pub(crate) const NOT_TEXT: &'static str = "a panic whose payload is no text";

    /// The message of a panic whose payload is `payload`: its text when it is one, as every
    /// `panic!` with a message makes it, else [`NOT_TEXT`](Self::NOT_TEXT).
    pub(crate) fn of(payload: Box<dyn Any + Send>) -> Self {
        match payload.downcast::<String>() {
            Ok(text) => Self(Cow::Owned(*text)),
            Err(payload) => Self(Cow::Borrowed(
                payload
                    .downcast_ref::<&'static str>()
                    .copied()
                    .unwrap_or(Self::NOT_TEXT),
            )),
        }
    }

    /// The message's text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PanicMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How a work ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended<T> {
    /// It returned its value.
    Returned(T),
    /// It panicked.
    Panicked(PanicMessage),
    /// Its runtime aborted it: a runtime shut down before the work ended.
    Aborted,
}

impl<T> Ended<T> {
    /// The end that `joined`, a task's join, says.
    pub(crate) fn of(joined: Result<T, JoinError>) -> Self {
        match joined {
            Ok(value) => Self::Returned(value),
            Err(error) => match error.try_into_panic() {
                Ok(payload) => Self::Panicked(PanicMessage::of(payload)),
                Err(_cancelled) => Self::Aborted,
            },
        }
    }
}

/// One supervised work (ADR-157 items 2 and 4): it runs as a tokio task, with a [`Stop`] its owner
/// requests, and its end is kept once seen. A daemon's single job is one, and so is a recorder of
/// skein-sim's on a runtime of its own (ADR-157 item 3, [`Task::spawn_on`]).
///
/// No work runs detached: dropping a `Task` requests its stop (a `DropGuard`), as
/// [`stop`](Self::stop) does without waiting, so the work ends once it sees it.
#[derive(Debug)]
#[must_use = "dropping a Task requests its work's stop at once"]
pub struct Task<T> {
    name: TaskName,
    stop: DropGuard,
    handle: JoinHandle<T>,
    /// The end, once [`Task::ended`] has seen it: the handle, which completed, is not polled again.
    end: Option<Ended<T>>,
}

impl<T: Send + 'static> Task<T> {
    /// Runs `work` on this runtime, with the stop the task requests.
    ///
    /// # Panics
    /// Outside a tokio runtime, as `tokio::spawn` does.
    pub fn spawn<F, Fut>(name: TaskName, work: F) -> Self
    where
        F: FnOnce(Stop) -> Fut,
        Fut: Future<Output = T> + Send + 'static,
    {
        Self::spawn_on(&Handle::current(), name, work)
    }

    /// Runs `work` on the runtime of `handle`, with the stop the task requests: a runtime of its
    /// own, on a thread its caller keeps (ADR-157 item 3). The task is awaited from any runtime.
    pub fn spawn_on<F, Fut>(handle: &Handle, name: TaskName, work: F) -> Self
    where
        F: FnOnce(Stop) -> Fut,
        Fut: Future<Output = T> + Send + 'static,
    {
        let token = CancellationToken::new();
        let future = work(Stop::of(token.clone())).instrument(name.span());
        Self {
            name,
            stop: token.drop_guard(),
            handle: handle.spawn(future),
            end: None,
        }
    }
}

impl<T> Task<T> {
    /// The task's name.
    #[must_use]
    pub const fn name(&self) -> TaskName {
        self.name
    }

    /// Completes once the work has ended, with its end. Cancel-safe: a wait dropped before the end
    /// loses nothing, and the end is kept, so a later call returns it again (#374).
    pub async fn ended(&mut self) -> &Ended<T> {
        if let Some(ref end) = self.end {
            end
        } else {
            let end = Ended::of((&mut self.handle).await);
            self.end.insert(end)
        }
    }

    /// Requests the work's stop and waits for its end.
    pub async fn stop(self) -> Ended<T> {
        let Self {
            stop, handle, end, ..
        } = self;
        drop(stop);
        if let Some(end) = end {
            end
        } else {
            Ended::of(handle.await)
        }
    }
}

#[cfg(test)]
mod tests;
