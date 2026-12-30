// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why a netlink request failed, or its socket could not be opened: the kernel's refusal, its
//! errno, or the socket's or the exchange's failure. A refusal that says the interface asked about
//! is not there ([`gone`], [`refused_as_gone`]) is what a node that is off or booting gives.

use std::io;

use thiserror::Error;
use wl_nl80211::Nl80211Error;

use super::NetlinkSocket;

/// Why a netlink request failed, or its socket could not be opened.
#[derive(Debug, Error)]
pub enum NetlinkError {
    /// The kernel refused the request.
    #[error("the kernel refused it")]
    Refused(#[source] io::Error),
    /// A netlink socket could not be opened.
    #[error("opening a {0} socket")]
    Socket(NetlinkSocket, #[source] io::Error),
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

impl NetlinkError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Refused(_) => "refused",
            Self::Socket(..) | Self::GenericSocket(_) => "socket",
            Self::Genetlink(_) | Self::Nl80211(_) | Self::Rtnetlink(_) => "netlink",
            Self::NoReply => "no-reply",
        }
    }
}

/// The error of an rtnetlink request: the kernel's refusal is its errno
/// ([`NetlinkError::Refused`]), anything else the exchange's failure ([`NetlinkError::Rtnetlink`]).
pub(crate) fn refused(e: rtnetlink::Error) -> NetlinkError {
    if let rtnetlink::Error::NetlinkError(message) = &e {
        NetlinkError::Refused(message.to_io())
    } else {
        NetlinkError::Rtnetlink(Box::new(e))
    }
}

/// Whether the kernel's refusal `error` says the interface asked about is not there (`ENODEV`).
pub(crate) fn gone(error: &io::Error) -> bool {
    error.raw_os_error() == Some(nix::libc::ENODEV)
}

/// Whether nl80211's failure `error` is the kernel's refusal because the interface asked about is
/// not there ([`gone`]).
pub(crate) fn refused_as_gone(error: &Nl80211Error) -> bool {
    matches!(error, Nl80211Error::NetlinkError { error, .. } if gone(&error.to_io()))
}

#[cfg(test)]
mod tests;
