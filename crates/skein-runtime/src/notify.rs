// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The service manager's notifications (`sd_notify(3)`) behind a port: [`Notifier`], and
//! [`SdNotify`] on the `sd-notify` crate (ADR-206).

use std::io;

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// A state a daemon tells the service manager (`sd_notify(3)`); the text form is the datagram's
/// assignment.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Notice {
    /// Started: the configuration loaded and the socket bound (`Type=notify`).
    #[strum(to_string = "READY=1")]
    Ready,
    /// Stopping: the shutdown's drain begins.
    #[strum(to_string = "STOPPING=1")]
    Stopping,
    /// Alive, for the watchdog (`WatchdogSec=`, 07 §8.1).
    #[strum(to_string = "WATCHDOG=1")]
    Watchdog,
}

impl TextForm for Notice {
    const WHAT: &'static str = "notice";
}

/// Where a daemon's notices go (AGENTS.md *External systems behind ports*): the service manager's
/// socket ([`SdNotify`]), or a test's record. One datagram each, with no reply, so synchronous.
pub trait Notifier {
    /// Sends `notice`.
    ///
    /// # Errors
    /// [`NotifyError`] if it could not be sent.
    fn notify(&self, notice: Notice) -> Result<(), NotifyError>;
}

/// The service manager's socket, `$NOTIFY_SOCKET`, through the `sd-notify` crate. A daemon run by
/// hand has none, and its notices go nowhere, as `sd_notify(3)`'s. Only [`run`](crate::run) makes
/// one, for its daemon, so no other task can ping the watchdog (ADR-192 item 1): its field is
/// private.
///
/// ```compile_fail,E0423
/// use skein_runtime::SdNotify;
///
/// let pinger = SdNotify(());
/// ```
#[derive(Debug, Clone, Copy)]
pub struct SdNotify(());

impl SdNotify {
    /// The daemon's notifier, which only `run` makes.
    pub(crate) const fn new() -> Self {
        Self(())
    }
}

impl Notifier for SdNotify {
    #[expect(
        clippy::disallowed_methods,
        reason = "the one notifier of the service manager, which only run makes (ADR-192 item 1)"
    )]
    fn notify(&self, notice: Notice) -> Result<(), NotifyError> {
        let state = match notice {
            Notice::Ready => sd_notify::NotifyState::Ready,
            Notice::Stopping => sd_notify::NotifyState::Stopping,
            Notice::Watchdog => sd_notify::NotifyState::Watchdog,
        };
        sd_notify::notify(&[state]).map_err(|source| NotifyError { notice, source })
    }
}

/// A notice that could not be sent.
#[derive(Debug, Error)]
#[error("sending {notice} to the service manager")]
pub struct NotifyError {
    notice: Notice,
    #[source]
    source: io::Error,
}

/// The kind of a [`NotifyError`], the notice that was not sent: its label in logs and metrics.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotifyErrorKind {
    /// `READY=1` was not sent.
    #[strum(to_string = "notify-ready")]
    Ready,
    /// `STOPPING=1` was not sent.
    #[strum(to_string = "notify-stopping")]
    Stopping,
    /// `WATCHDOG=1` was not sent.
    #[strum(to_string = "notify-watchdog")]
    Watchdog,
}

impl TextForm for NotifyErrorKind {
    const WHAT: &'static str = "notify error";
}

impl HasKind for NotifyError {
    type Kind = NotifyErrorKind;

    fn kind(&self) -> NotifyErrorKind {
        match self.notice {
            Notice::Ready => NotifyErrorKind::Ready,
            Notice::Stopping => NotifyErrorKind::Stopping,
            Notice::Watchdog => NotifyErrorKind::Watchdog,
        }
    }
}

#[cfg(any(test, feature = "test-util"))]
mod testing;
#[cfg(test)]
mod tests;
