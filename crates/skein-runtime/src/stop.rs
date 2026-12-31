// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! [`Stop`]: the request that a work end, as the work sees it.

use std::future::Future;

use tokio_util::sync::CancellationToken;

/// The request that a work end (ADR-157 item 2): a supervised task waits for it and then ends. Only
/// what owns the work asks for it: the supervisor at the shutdown, a [`Task`](crate::Task) when it
/// is stopped or dropped. The work only waits.
///
/// The field is private, so a work cannot make a stop of its own and pass it off as its owner's:
///
/// ```compile_fail,E0423
/// use skein_runtime::Stop;
///
/// let stop = Stop(Default::default());
/// ```
#[derive(Debug, Clone)]
pub struct Stop(CancellationToken);

impl Stop {
    /// The stop of `token`, which its owner cancels.
    pub(crate) const fn of(token: CancellationToken) -> Self {
        Self(token)
    }

    /// Requests the stop: only its owner does, inside this crate (the daemon at a signal).
    pub(crate) fn request(&self) {
        self.0.cancel();
    }

    /// Completes once the stop is requested. Cancel-safe, so a `select!` loop may make it anew on
    /// each turn (ADR-157, *Findings*).
    pub async fn requested(&self) {
        self.0.cancelled().await;
    }

    /// The same as [`requested`](Self::requested), owning its stop: a `'static` future, for what
    /// takes one (axum's graceful shutdown, an event stream's end).
    pub fn requested_owned(self) -> impl Future<Output = ()> + Send + 'static {
        self.0.cancelled_owned()
    }

    /// Whether the stop is requested.
    #[must_use]
    pub fn is_requested(&self) -> bool {
        self.0.is_cancelled()
    }
}
