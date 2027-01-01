// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A request sent again until its reply or a failure the rules never send again (ADR-184 item 4,
//! amended by ADR-207): [`Backoff`]'s delays, one table per phase of an attempt
//! ([`Retry::after_open`], [`Retry::after_exchange`], [`plain_post_exchange`]), and
//! [`Client::send_retrying`], which runs them: a plain POST's connection is opened again, the
//! request itself exchanged once.

use std::iter::FusedIterator;
use std::time::Duration;

use skein_common::error::{ErrorChain, HasKind, is_kind};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tracing::{debug, info, warn};

use crate::client::{
    AttemptError, AttemptErrorKind, Client, ExchangeError, ExchangeErrorKind, OpenError,
    OpenErrorKind, Opened, Reply, Request,
};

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
/// Own code, not a crate's: backon multiplies by an `f32` factor, so its second delay is
/// 1.600000024 s and the second retry starts at 2.601 s, not 2.6 s; tokio-retry2 truncates each
/// delay to the millisecond (15.809 s instead of 15.810 s); tokio-retry cannot write
/// 1000 ms × 1.6ⁿ; and backoff is unmaintained (RUSTSEC-2025-0012).
#[derive(Debug)]
struct Backoff {
    next: Duration,
}

impl Backoff {
    /// A request's delays, from the first.
    const fn new() -> Self {
        Self { next: FIRST_DELAY }
    }

    /// The delay before the next attempt; the one after it grows.
    fn next_delay(&mut self) -> Duration {
        let delay = self.next;
        self.next = delay
            .checked_mul(GROWTH_NUMERATOR)
            .and_then(|grown| grown.checked_div(GROWTH_DENOMINATOR))
            .map_or(MAX_DELAY, |grown| grown.min(MAX_DELAY));
        delay
    }
}

impl Iterator for Backoff {
    type Item = Duration;

    fn next(&mut self) -> Option<Duration> {
        Some(self.next_delay())
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (usize::MAX, None)
    }
}

impl FusedIterator for Backoff {}

/// Whether a request may reach its peer twice (ADR-184 item 4, ADR-207; RFC 9110 §9.2.2).
#[derive(Debug, Clone, Copy)]
enum RequestClass {
    /// GET and PUT, which can be repeated, and a POST with any precondition (`If-Match` or
    /// `If-None-Match: *`), whose repeat after a lost reply gets 412 once the first has run
    /// (ADR-182 item 4, ADR-207).
    Idempotent,
    /// A plain POST, which may have run already when its reply is lost.
    PlainPost,
}

impl Request {
    /// Whether this request may reach its peer twice.
    const fn class(&self) -> RequestClass {
        match self {
            Self::Get(_) | Self::Put(..) | Self::PostConditional { .. } => RequestClass::Idempotent,
            Self::Post(..) => RequestClass::PlainPost,
        }
    }
}

/// What the rules make of a failed phase, and why (ADR-184 item 4, ADR-207).
#[derive(Debug, Clone, Copy)]
enum Retry {
    /// Again, after the backoff's next delay.
    Again(Again),
    /// Not again: the caller gets the failure.
    Never(Never),
}

/// Why a failed phase is tried again.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Again {
    /// A missing socket or a refused connection (`ENOENT`, `ECONNREFUSED`): no peer listens, so no
    /// request reached one; whatever the request.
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

const _: () = is_kind::<Again>();

/// Why a failed request is not sent again. Whether it may have run depends on the phase it failed
/// in ([`NotRetried::error`]): a failure to open sent nothing, a failure of the exchange came
/// after the request was written.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Never {
    /// A plain POST that met a failure an idempotent request is tried again after. In its
    /// exchange (a 503, a connection closed before the reply, a timeout) it may have run; at the
    /// open (a full listen queue) it was not sent, and ADR-207 still does not open it again.
    #[strum(to_string = "plain-post")]
    PlainPost,
    /// A failure no request is tried again after: an answer (412, another 4xx or 5xx), or a
    /// failure a repeat would meet again (another connect failure, a broken exchange, a reply over
    /// the limit). After its exchange, the request may have run.
    #[strum(to_string = "final")]
    Final,
}

impl TextForm for Never {
    const WHAT: &'static str = "no-retry reason";
}

const _: () = is_kind::<Never>();

impl Retry {
    /// What the rules make of a connection of a request of `class` that did not open with `kind`.
    const fn after_open(class: RequestClass, kind: OpenErrorKind) -> Self {
        match kind {
            OpenErrorKind::SocketMissing | OpenErrorKind::Refused => Self::Again(Again::NoListener),
            OpenErrorKind::Busy => match class {
                RequestClass::Idempotent => Self::Again(Again::Unserved),
                RequestClass::PlainPost => Self::Never(Never::PlainPost),
            },
            OpenErrorKind::Connect => Self::Never(Never::Final),
        }
    }

    /// What the rules make of an idempotent request's exchange that failed with `kind`: ADR-184
    /// item 4's table, with ADR-207's timeout.
    const fn after_exchange(kind: ExchangeErrorKind) -> Self {
        match kind {
            ExchangeErrorKind::ClosedBeforeReply
            | ExchangeErrorKind::Timeout
            | ExchangeErrorKind::Unavailable => Self::Again(Again::Unserved),
            ExchangeErrorKind::Transport
            | ExchangeErrorKind::PreconditionFailed
            | ExchangeErrorKind::Status
            | ExchangeErrorKind::TooLarge => Self::Never(Never::Final),
        }
    }
}

/// Why a plain POST whose exchange failed with `kind` is not sent again: its connection opened,
/// so the failure never says that no peer listened.
const fn plain_post_exchange(kind: ExchangeErrorKind) -> Never {
    match kind {
        ExchangeErrorKind::ClosedBeforeReply
        | ExchangeErrorKind::Timeout
        | ExchangeErrorKind::Unavailable => Never::PlainPost,
        ExchangeErrorKind::Transport
        | ExchangeErrorKind::PreconditionFailed
        | ExchangeErrorKind::Status
        | ExchangeErrorKind::TooLarge => Never::Final,
    }
}

impl Client {
    /// `request` until its reply, or a failure the rules do not try again (ADR-184 item 4,
    /// ADR-207), with ADR-184's delays between the attempts. An idempotent request is opened and
    /// sent again after a failure the rules allow; a plain POST's connection is opened again while
    /// no peer listens, then the POST is exchanged once.
    ///
    /// A peer that is down is waited for as long as it takes, so a daemon runs this in a supervised
    /// task, never in the loop that pings the watchdog (ADR-175 item 5), and selects it against
    /// its [`Stop`](crate::Stop): dropped, it ends at once and leaves no task.
    ///
    /// # Errors
    /// [`NotRetried`] with the failure, why it is not tried again, and the retries before it.
    pub async fn send_retrying(&self, request: &Request) -> Result<Reply, NotRetried> {
        let mut attempts = Attempts::new(self, request);
        let reply = match attempts.class {
            RequestClass::Idempotent => loop {
                let opened = self.open_retrying(&mut attempts).await?;
                match opened.exchange(request).await {
                    Ok(reply) => break reply,
                    Err(error) => attempts.after_exchange(error).await?,
                }
            },
            RequestClass::PlainPost => {
                let opened = self.open_retrying(&mut attempts).await?;
                opened
                    .exchange(request)
                    .await
                    .map_err(|error| attempts.plain_post_failed(error))?
            }
        };
        attempts.answered();
        Ok(reply)
    }

    /// A connection to the peer, opened again as the rules allow.
    async fn open_retrying(&self, attempts: &mut Attempts<'_>) -> Result<Opened, NotRetried> {
        loop {
            match self.open().await {
                Ok(opened) => return Ok(opened),
                Err(error) => attempts.after_open(error).await?,
            }
        }
    }
}

/// A request's retries: its client and request, which its log lines name, its class, its retries
/// so far, and its backoff.
#[derive(Debug)]
struct Attempts<'a> {
    client: &'a Client,
    request: &'a Request,
    class: RequestClass,
    backoff: Backoff,
    retries: u32,
}

impl<'a> Attempts<'a> {
    const fn new(client: &'a Client, request: &'a Request) -> Self {
        Self {
            client,
            request,
            class: request.class(),
            backoff: Backoff::new(),
            retries: 0,
        }
    }

    /// After a connection that did not open with `error`: the next delay slept and the retry
    /// counted, if the rules open it again.
    async fn after_open(&mut self, error: OpenError) -> Result<(), NotRetried> {
        match Retry::after_open(self.class, error.kind()) {
            Retry::Again(why) => {
                self.log_retry(
                    why,
                    &error,
                    error.kind().into(),
                    "opening the connection again",
                );
                drop(error);
                self.wait_for_the_next_delay().await;
                self.retries = self.retries.saturating_add(1);
                Ok(())
            }
            Retry::Never(why) => Err(self.not_retried(why, error.into())),
        }
    }

    /// After an idempotent request's exchange that failed with `error`: the next delay slept and
    /// the retry counted, if the rules send it again.
    async fn after_exchange(&mut self, error: ExchangeError) -> Result<(), NotRetried> {
        match Retry::after_exchange(error.kind()) {
            Retry::Again(why) => {
                let error = self.client.exchange_failed(error);
                self.log_retry(why, &error, error.kind(), "sending the request again");
                // The failure, whose body may be up to 2 MiB, is dropped before the sleep.
                drop(error);
                self.wait_for_the_next_delay().await;
                self.retries = self.retries.saturating_add(1);
                Ok(())
            }
            Retry::Never(why) => Err(self.not_retried(why, self.client.exchange_failed(error))),
        }
    }

    /// The failure of a plain POST whose exchange failed with `error`: never sent again.
    fn plain_post_failed(&self, error: ExchangeError) -> NotRetried {
        let why = plain_post_exchange(error.kind());
        self.not_retried(why, self.client.exchange_failed(error))
    }

    const fn not_retried(&self, why: Never, error: AttemptError) -> NotRetried {
        NotRetried {
            why,
            retries: self.retries,
            error,
        }
    }

    async fn wait_for_the_next_delay(&mut self) {
        tokio::time::sleep(self.backoff.next_delay()).await;
    }

    /// Logs a retry: the first at warn level, the next at debug, each with the peer's socket, the
    /// request's method and route, the failure's kind and chain, and why the phase is tried
    /// again. The fields are formatted for a line written only, never for a request that needs no
    /// retry (`obs-log-overhead`).
    fn log_retry(
        &self,
        why: Again,
        error: &(dyn std::error::Error + 'static),
        kind: AttemptErrorKind,
        what: &'static str,
    ) {
        let socket = self.client.socket().as_path().display();
        let method = self.request.method();
        let path = self.request.path().as_str();
        if self.retries == 0 {
            warn!(%socket, %method, path, %kind, reason = %why, error = %ErrorChain(error), "{what}");
        } else {
            debug!(%socket, %method, path, %kind, reason = %why, retries = self.retries, error = %ErrorChain(error), "{what}");
        }
    }

    /// Logs a reply that came after retries.
    fn answered(&self) {
        if self.retries > 0 {
            let socket = self.client.socket().as_path().display();
            let method = self.request.method();
            let path = self.request.path().as_str();
            info!(%socket, %method, path, retries = self.retries, "the peer answered after retries");
        }
    }
}

/// A request's failure that the rules do not try again, why, and the retries before it.
#[derive(Debug, Error)]
#[error("not sent again ({why}) after {retries} retries")]
pub struct NotRetried {
    why: Never,
    retries: u32,
    #[source]
    error: AttemptError,
}

impl NotRetried {
    /// The failure, whose phase says whether the request may have run: a 412's
    /// [`ExchangeError::PreconditionFailed`] with its body, for one.
    #[must_use]
    pub const fn error(&self) -> &AttemptError {
        &self.error
    }

    /// The failure, owned.
    #[must_use]
    pub fn into_error(self) -> AttemptError {
        self.error
    }

    /// Why it is not tried again.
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
