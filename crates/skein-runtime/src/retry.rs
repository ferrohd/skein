// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A request sent again until its reply or a failure the rules never send again (ADR-184 item 4,
//! amended by ADR-207): [`Backoff`]'s delays, [`Retry::of`]'s table of which failures are sent
//! again for which requests, and [`Client::send_retrying`], which runs them: a plain POST's
//! connection is opened again, the request itself sent once.

use std::iter::FusedIterator;
use std::time::Duration;

use skein_common::error::{ErrorChain, HasKind};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tracing::{debug, info, warn};

use crate::client::{AttemptError, AttemptErrorKind, Client, Opened, Reply, Request};

/// The delay before the first retry: 1 s, gRPC's connection backoff (ADR-184 item 4).
const FIRST_DELAY: Duration = Duration::from_secs(1);
/// The numerator of each delay's growth over the one before, 1.6 = 8/5 (ADR-184 item 4): a
/// multiplication and a division of whole nanoseconds keep every delay exact.
const GROWTH_NUMERATOR: u32 = 8;
/// The denominator of each delay's growth over the one before (ADR-184 item 4).
const GROWTH_DENOMINATOR: u32 = 5;
/// The longest delay: 15 s, T27's recovery limit (ADR-184 item 4, 08 §4).
const MAX_DELAY: Duration = Duration::from_secs(15);

/// The delays between a request's attempts (ADR-184 item 4): 1 s, then each 1.6 times the one
/// before, at most 15 s, without jitter, without end. Each request starts its own.
///
/// tokio's timer rounds each sleep's deadline up to the next millisecond, so each retry starts
/// less than 1 ms after ADR-184's schedule (the 6.5536 s delay from 9.256 s ends at 15.810 s).
///
/// Own code, not a crate's: backon multiplies by an `f32` factor (1.6 is 1.600000024 s, which
/// tokio rounds to 2.601 s instead of 2.6 s), tokio-retry2 truncates each delay to the
/// millisecond (15.809 s instead of 15.810 s), tokio-retry cannot write 1000 ms × 1.6ⁿ, and
/// backoff is unmaintained (RUSTSEC-2025-0012).
#[derive(Debug)]
struct Backoff {
    next: Duration,
}

impl Backoff {
    /// A request's delays, from the first.
    const fn new() -> Self {
        Self { next: FIRST_DELAY }
    }
}

impl Iterator for Backoff {
    type Item = Duration;

    fn next(&mut self) -> Option<Duration> {
        let delay = self.next;
        self.next = delay
            .checked_mul(GROWTH_NUMERATOR)
            .and_then(|grown| grown.checked_div(GROWTH_DENOMINATOR))
            .map_or(MAX_DELAY, |grown| grown.min(MAX_DELAY));
        Some(delay)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (usize::MAX, None)
    }
}

impl FusedIterator for Backoff {}

/// Whether a request may reach its peer twice (ADR-184 item 4, ADR-207; RFC 9110 §9.2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestClass {
    /// GET and PUT, which can be repeated, and the conditional POST, whose repeat after a lost
    /// reply gets 412 (ADR-182 item 4).
    Idempotent,
    /// A plain POST, which may have run already when its reply is lost.
    PlainPost,
}

impl Request {
    /// Whether this request may reach its peer twice.
    const fn class(&self) -> RequestClass {
        match self {
            Self::Get(_) | Self::Put(..) | Self::PostIfMatch { .. } => RequestClass::Idempotent,
            Self::Post(..) => RequestClass::PlainPost,
        }
    }
}

/// What the rules make of a failed attempt, and why (ADR-184 item 4, ADR-207).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Retry {
    /// Sent again, after the backoff's next delay.
    Again(Again),
    /// Not sent again: the caller gets the failure.
    Never(Never),
}

/// Why a failed attempt is sent again.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Again {
    /// A missing socket or a refused connection (`ENOENT`, `ECONNREFUSED`): no peer listens, so the
    /// request never reached one; whatever the request.
    #[strum(to_string = "no-listener")]
    NoListener,
    /// The peer runs and did not serve the request (503, a full listen queue), or its reply was
    /// lost (the connection closed before it, or it timed out while the peer is being
    /// restarted); an idempotent request only.
    #[strum(to_string = "unserved")]
    Unserved,
}

impl TextForm for Again {
    const WHAT: &'static str = "retry reason";
}

/// Why a failed request is not sent again.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Never {
    /// A plain POST that met a failure an idempotent request is sent again for: it is sent again
    /// only while no peer listens, as it may have run already.
    #[strum(to_string = "plain-post")]
    PlainPost,
    /// A failure no request is sent again for: an answer (412, another 4xx or 5xx), or a failure
    /// a repeat would meet again (a reply over the limit, a malformed `ETag`, another connect
    /// failure, a broken exchange).
    #[strum(to_string = "final")]
    Final,
}

impl TextForm for Never {
    const WHAT: &'static str = "no-retry reason";
}

impl Retry {
    /// What the rules make of a failure of `kind` for a request of `class`: ADR-184 item 4's
    /// table, with ADR-207's timeout and `EAGAIN`.
    const fn of(class: RequestClass, kind: AttemptErrorKind) -> Self {
        match kind {
            AttemptErrorKind::SocketMissing | AttemptErrorKind::Refused => {
                Self::Again(Again::NoListener)
            }
            AttemptErrorKind::Busy
            | AttemptErrorKind::ClosedBeforeReply
            | AttemptErrorKind::Timeout
            | AttemptErrorKind::Unavailable => match class {
                RequestClass::Idempotent => Self::Again(Again::Unserved),
                RequestClass::PlainPost => Self::Never(Never::PlainPost),
            },
            AttemptErrorKind::Connect
            | AttemptErrorKind::Transport
            | AttemptErrorKind::PreconditionFailed
            | AttemptErrorKind::Status
            | AttemptErrorKind::TooLarge
            | AttemptErrorKind::EntityTag => Self::Never(Never::Final),
        }
    }
}

impl Client {
    /// `request` until its reply, or a failure the rules do not send again (ADR-184 item 4,
    /// ADR-207), with ADR-184's delays between the attempts. An idempotent request is sent again
    /// after a failure the rules allow; a plain POST's connection is opened again while no peer
    /// listens, then the POST is sent once.
    ///
    /// A peer that is down is waited for as long as it takes, so a daemon runs this in a supervised
    /// task, never in the loop that pings the watchdog (ADR-175 item 5), and selects it against
    /// its [`Stop`](crate::Stop): dropped, it ends at once and leaves no task.
    ///
    /// # Errors
    /// [`NotRetried`] with the failure, why it is not sent again, and the retries before it.
    #[tracing::instrument(
        level = "info",
        skip_all,
        fields(
            socket = %self.socket().as_path().display(),
            method = request.method(),
            path = request.path().as_str(),
        )
    )]
    pub async fn send_retrying(&self, request: &Request) -> Result<Reply, NotRetried> {
        let mut attempts = Attempts::new();
        let reply = match request.class() {
            RequestClass::Idempotent => loop {
                match self.send(request).await {
                    Ok(reply) => break reply,
                    Err(error) => attempts.after(RequestClass::Idempotent, error).await?,
                }
            },
            RequestClass::PlainPost => {
                let opened = self.open_retrying(&mut attempts).await?;
                opened
                    .exchange(request)
                    .await
                    .map_err(|error| attempts.refused(RequestClass::PlainPost, error.into()))?
            }
        };
        if attempts.retries > 0 {
            info!(
                retries = attempts.retries,
                "the peer answered after retries"
            );
        }
        Ok(reply)
    }

    /// A connection to the peer, opened again while no peer listens: a plain POST's retries,
    /// none of which sends it.
    async fn open_retrying(&self, attempts: &mut Attempts) -> Result<Opened, NotRetried> {
        loop {
            match self.open().await {
                Ok(opened) => return Ok(opened),
                Err(error) => {
                    attempts
                        .after(RequestClass::PlainPost, error.into())
                        .await?;
                }
            }
        }
    }
}

/// A request's retries so far, and its backoff.
#[derive(Debug)]
struct Attempts {
    backoff: Backoff,
    retries: u32,
}

impl Attempts {
    const fn new() -> Self {
        Self {
            backoff: Backoff::new(),
            retries: 0,
        }
    }

    /// After `error` of a request of `class`: the backoff's next delay slept, if the rules send it
    /// again.
    async fn after(&mut self, class: RequestClass, error: AttemptError) -> Result<(), NotRetried> {
        match Retry::of(class, error.kind()) {
            Retry::Again(why) => {
                self.log(why, &error);
                // The failure, whose body may be up to 2 MiB, is dropped before the sleep.
                drop(error);
                self.sleep().await;
                Ok(())
            }
            Retry::Never(why) => Err(self.not_retried(why, error)),
        }
    }

    /// The failure of a request of `class` that is not sent again: `error`, with why.
    fn refused(&self, class: RequestClass, error: AttemptError) -> NotRetried {
        match Retry::of(class, error.kind()) {
            // The exchange of a plain POST is never sent again, even for a failure an idempotent
            // one would be: its connection opened, so no failure of it says no peer listened.
            Retry::Again(_) => self.not_retried(Never::PlainPost, error),
            Retry::Never(why) => self.not_retried(why, error),
        }
    }

    const fn not_retried(&self, why: Never, error: AttemptError) -> NotRetried {
        NotRetried {
            why,
            retries: self.retries,
            error,
        }
    }

    /// Logs a retry: the first at warn level, the next at debug, each with the failure's kind and
    /// chain and why it is sent again.
    fn log(&self, why: Again, error: &AttemptError) {
        if self.retries == 0 {
            warn!(kind = %error.kind(), reason = %why, error = %ErrorChain(error), "sending the request again");
        } else {
            debug!(kind = %error.kind(), reason = %why, retries = self.retries, error = %ErrorChain(error), "sending the request again");
        }
    }

    async fn sleep(&mut self) {
        let delay = self.backoff.next().unwrap_or(MAX_DELAY);
        tokio::time::sleep(delay).await;
        self.retries = self.retries.saturating_add(1);
    }
}

/// A request's failure that the rules do not send again, why, and the retries before it.
#[derive(Debug, Error)]
#[error("not sent again ({why}) after {retries} retries")]
pub struct NotRetried {
    why: Never,
    retries: u32,
    #[source]
    error: AttemptError,
}

impl NotRetried {
    /// The failure: a 412's [`ExchangeError::PreconditionFailed`](crate::ExchangeError) with its
    /// body, for one.
    #[must_use]
    pub const fn error(&self) -> &AttemptError {
        &self.error
    }

    /// The failure, owned.
    #[must_use]
    pub fn into_error(self) -> AttemptError {
        self.error
    }

    /// Why it is not sent again.
    #[must_use]
    pub const fn why(&self) -> Never {
        self.why
    }

    /// The retries before it.
    #[must_use]
    pub const fn retries(&self) -> u32 {
        self.retries
    }
}

impl HasKind for NotRetried {
    type Kind = AttemptErrorKind;

    /// The failure's kind.
    fn kind(&self) -> AttemptErrorKind {
        self.error.kind()
    }
}

#[cfg(test)]
mod tests;
