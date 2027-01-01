// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why a netlink request failed, or its socket could not be opened: the kernel's refusal, its
//! errno read where the reply enters ([`NetlinkError::nack`], and the `From` conversions of
//! rtnetlink's and wl-nl80211's errors), or the socket's or the exchange's failure. A caller tells
//! refusals apart by matching their errno: [`GONE`], the interface asked about not there, is what
//! a node that is off or booting gives.

use netlink_packet_core::ErrorMessage;
use nix::errno::Errno;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use wl_nl80211::Nl80211Error;

use super::NetlinkSocket;

/// The refusal that says the interface asked about is not there (`ENODEV`): a node that is off or
/// booting, or an interface gone since a dump found it.
pub const GONE: Errno = Errno::ENODEV;

/// Why a netlink request failed, or its socket could not be opened.
#[derive(Debug, Error)]
pub enum NetlinkError {
    /// The kernel refused the request, with this errno.
    #[error("the kernel refused it")]
    Refused(#[source] Errno),
    /// A netlink socket could not be opened.
    #[error("opening a {0} socket")]
    Socket(NetlinkSocket, #[source] std::io::Error),
    /// A generic netlink socket could not be opened.
    #[error("opening a generic netlink socket")]
    GenericSocket(#[source] genetlink::GenetlinkError),
    /// A generic netlink request could not be sent.
    #[error("a generic netlink request")]
    Genetlink(#[source] genetlink::GenetlinkError),
    /// An nl80211 request failed. Boxed, as it is the largest of these errors (80 bytes in
    /// wl-nl80211 1.0.0-rc3), and every result of a port carries this type.
    #[error("an nl80211 request")]
    Nl80211(#[source] Box<Nl80211Error>),
    /// An rtnetlink exchange failed: the socket, or a reply that is not one. Boxed, as
    /// [`Self::Nl80211`] is (80 bytes in rtnetlink 1.0.0-rc2).
    #[error("rtnetlink")]
    Rtnetlink(#[source] Box<rtnetlink::Error>),
    /// The kernel acknowledged nothing.
    #[error("the kernel did not reply")]
    NoReply,
}

/// The kind of a [`NetlinkError`]: its label in logs and metrics (ADR-216). Several errors share
/// one, as a count tells a refusal from a socket or an exchange that failed, not which crate's
/// error it was.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetlinkErrorKind {
    /// The kernel refused the request ([`NetlinkError::Refused`]).
    #[strum(to_string = "refused")]
    Refused,
    /// A socket could not be opened ([`NetlinkError::Socket`], [`NetlinkError::GenericSocket`]).
    #[strum(to_string = "socket")]
    Socket,
    /// A request or its reply failed on the way ([`NetlinkError::Genetlink`],
    /// [`NetlinkError::Nl80211`], [`NetlinkError::Rtnetlink`]).
    #[strum(to_string = "netlink")]
    Netlink,
    /// The kernel acknowledged nothing ([`NetlinkError::NoReply`]).
    #[strum(to_string = "no-reply")]
    NoReply,
}

impl TextForm for NetlinkErrorKind {
    const WHAT: &'static str = "netlink error";
}

impl NetlinkError {
    /// Its kind, its label in logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> NetlinkErrorKind {
        match self {
            Self::Refused(_) => NetlinkErrorKind::Refused,
            Self::Socket(..) | Self::GenericSocket(_) => NetlinkErrorKind::Socket,
            Self::Genetlink(_) | Self::Nl80211(_) | Self::Rtnetlink(_) => NetlinkErrorKind::Netlink,
            Self::NoReply => NetlinkErrorKind::NoReply,
        }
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
/// ([`NetlinkError::Refused`]), anything else the exchange's failure ([`NetlinkError::Rtnetlink`]).
impl From<rtnetlink::Error> for NetlinkError {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "rtnetlink's error is foreign and grows; all but the kernel's NACK is the exchange's failure"
    )]
    fn from(error: rtnetlink::Error) -> Self {
        match error {
            rtnetlink::Error::NetlinkError(nack) => Self::nack(&nack),
            failed => Self::Rtnetlink(Box::new(failed)),
        }
    }
}

/// The error of an nl80211 request: the kernel's refusal is its errno
/// ([`NetlinkError::Refused`]), anything else wl-nl80211's failure ([`NetlinkError::Nl80211`]).
impl From<Nl80211Error> for NetlinkError {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "wl-nl80211's error is foreign and grows; all but the kernel's NACK is wl-nl80211's failure"
    )]
    fn from(error: Nl80211Error) -> Self {
        match error {
            Nl80211Error::NetlinkError { error: nack, .. } => Self::nack(&nack),
            failed => Self::Nl80211(Box::new(failed)),
        }
    }
}

#[cfg(test)]
mod tests;
