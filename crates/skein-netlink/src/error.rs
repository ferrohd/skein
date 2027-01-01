// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why a netlink request failed, or its socket could not be opened: the kernel's refusal, its
//! errno read where the reply enters ([`NetlinkError::nack`], and the `From` conversions of
//! rtnetlink's and wl-nl80211's errors), or the socket's or the exchange's failure. A caller tells
//! refusals apart by matching their errno: [`GONE`], the interface asked about not there, is what
//! a node that is off or booting gives.

use std::io;

use genetlink::GenetlinkError;
use netlink_packet_core::ErrorMessage;
use nix::errno::Errno;
use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::task::JoinError;
use wl_nl80211::Nl80211Error;

use super::NetlinkSocket;

/// The refusal that says the interface asked about is not there (`ENODEV`): a node that is off or
/// booting, or an interface gone since a dump found it.
pub const GONE: Errno = Errno::ENODEV;

/// Why a netlink request failed, or its socket could not be opened. What failed is the variant; the
/// crate whose error says why is the source alone, behind [`SocketError`] and [`ExchangeError`], so
/// a caller matches what failed, never a foreign error.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(NetlinkErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`NetlinkError`]: its label in logs and metrics (ADR-216)."
)]
pub enum NetlinkError {
    /// The kernel refused the request, with this errno.
    #[error("the kernel refused it")]
    #[strum_discriminants(strum(to_string = "refused"))]
    Refused(#[source] Errno),
    /// A netlink socket could not be opened, or its descriptor duplicated.
    #[error(transparent)]
    #[strum_discriminants(strum(to_string = "socket"))]
    Socket(SocketError),
    /// A request or its reply failed on the way: the socket, or a reply that is not one.
    #[error(transparent)]
    // The label the three exchange errors it replaced had, kept so no series changes.
    #[strum_discriminants(strum(to_string = "netlink"))]
    Exchange(ExchangeError),
    /// The kernel acknowledged nothing.
    #[error("the kernel did not reply")]
    #[strum_discriminants(strum(to_string = "no-reply"))]
    NoReply,
    /// A connection's task panicked, a bug, found as the connection closed
    /// ([`Connection::close`](crate::Connection::close)).
    #[error(transparent)]
    #[strum_discriminants(strum(to_string = "connection-panicked"))]
    Panicked(ConnectionPanic),
}

impl TextForm for NetlinkErrorKind {
    const WHAT: &'static str = "netlink error kind";
}

/// Which netlink socket could not be opened, and why: the error of the crate that opened it, only
/// ever its source, as the log shows it and a caller may downcast it (an `io::Error`'s kind).
#[derive(Debug, Error)]
#[error(transparent)]
pub struct SocketError(SocketCause);

/// The socket and the crate's error behind a [`SocketError`], with what the log says of it.
#[derive(Debug, Error)]
enum SocketCause {
    /// The socket's system call failed: rtnetlink's socket, or a descriptor's duplicate.
    #[error("opening a {socket} socket")]
    Io {
        /// The socket.
        socket: NetlinkSocket,
        /// The system call's error.
        #[source]
        error: io::Error,
    },
    /// genetlink could not open its socket, or look its family up.
    #[error("opening a {} socket", NetlinkSocket::Generic)]
    Genetlink(#[source] GenetlinkError),
}

/// A connection's task that panicked: tokio's `JoinError` is only ever its source, as the log shows
/// it and a caller may downcast it. A value, not a resumed panic, so a teardown that closes a
/// connection still releases and removes all else and reports each failure (ADR-158 item 1).
#[derive(Debug, Error)]
#[error("a netlink connection's task panicked")]
pub struct ConnectionPanic(#[source] JoinError);

impl ConnectionPanic {
    /// The panic tokio's `JoinError` says the task ended with.
    pub(crate) const fn new(error: JoinError) -> Self {
        Self(error)
    }
}

/// Why a request or its reply failed on the way: the error of the crate that carried it, only ever
/// its source, as the log shows it. Boxed, as wl-nl80211's and rtnetlink's errors are 80 bytes
/// (1.0.0-rc3, 1.0.0-rc2), and every result of a port carries a [`NetlinkError`].
#[derive(Debug, Error)]
#[error(transparent)]
pub struct ExchangeError(Box<Exchange>);

/// The crate's error behind an [`ExchangeError`], with what the log says of it.
#[derive(Debug, Error)]
enum Exchange {
    /// A generic netlink request could not be sent, or its reply received.
    #[error("a generic netlink request")]
    Genetlink(#[source] GenetlinkError),
    /// An nl80211 request failed.
    #[error("an nl80211 request")]
    Nl80211(#[source] Nl80211Error),
    /// An rtnetlink exchange failed.
    #[error("rtnetlink")]
    Rtnetlink(#[source] rtnetlink::Error),
}

impl HasKind for NetlinkError {
    type Kind = NetlinkErrorKind;

    fn kind(&self) -> NetlinkErrorKind {
        self.into()
    }
}

impl NetlinkError {
    /// The socket of `socket` whose system call failed with `error`.
    pub(crate) const fn socket(socket: NetlinkSocket, error: io::Error) -> Self {
        Self::Socket(SocketError(SocketCause::Io { socket, error }))
    }

    /// The generic netlink socket genetlink could not open, with `error`.
    pub(crate) const fn generic_socket(error: GenetlinkError) -> Self {
        Self::Socket(SocketError(SocketCause::Genetlink(error)))
    }

    /// The generic netlink request or reply genetlink failed with `error`.
    pub(crate) fn genetlink(error: GenetlinkError) -> Self {
        Self::exchange(Exchange::Genetlink(error))
    }

    fn exchange(exchange: Exchange) -> Self {
        Self::Exchange(ExchangeError(Box::new(exchange)))
    }

    /// The kernel's refusal `nack`, whose code is its errno negated (netlink(7)).
    #[must_use]
    pub(crate) const fn nack(nack: &ErrorMessage) -> Self {
        Self::Refused(errno(nack.code))
    }
}

/// The errno a netlink message carries as `code`, negated, as a refusal's code or a dump's end's;
/// `saturating_abs`, as netlink-packet-core's `to_io` does, so a malformed `i32::MIN` stays one.
pub(crate) const fn errno(code: i32) -> Errno {
    Errno::from_raw(code.saturating_abs())
}

/// The error of an rtnetlink request: the kernel's refusal is its errno
/// ([`NetlinkError::Refused`]), anything else the exchange's failure ([`NetlinkError::Exchange`]).
impl From<rtnetlink::Error> for NetlinkError {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "rtnetlink's error is foreign and grows; all but the kernel's NACK is the exchange's failure"
    )]
    fn from(error: rtnetlink::Error) -> Self {
        match error {
            rtnetlink::Error::NetlinkError(nack) => Self::nack(&nack),
            failed => Self::exchange(Exchange::Rtnetlink(failed)),
        }
    }
}

/// The error of an nl80211 request: the kernel's refusal is its errno
/// ([`NetlinkError::Refused`]), anything else the exchange's failure ([`NetlinkError::Exchange`]).
impl From<Nl80211Error> for NetlinkError {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "wl-nl80211's error is foreign and grows; all but the kernel's NACK is wl-nl80211's failure"
    )]
    fn from(error: Nl80211Error) -> Self {
        match error {
            Nl80211Error::NetlinkError { error: nack, .. } => Self::nack(&nack),
            failed => Self::exchange(Exchange::Nl80211(failed)),
        }
    }
}

#[cfg(test)]
mod tests;
