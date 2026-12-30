// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the netlink error: rtnetlink's errors read as the kernel's refusal or the exchange's
//! failure, and the refusals that say the interface is gone.

use netlink_packet_core::ErrorMessage;
use nix::libc::{ENODEV, EPERM};
use rstest::rstest;

use super::*;

/// The kernel's NACK of `errno`, which it carries negated as its code (netlink(7)).
fn nack_message(errno: i32) -> ErrorMessage {
    let code = errno.checked_neg().expect("an errno");
    ErrorMessage::new(code, Vec::new(), Vec::new())
}

/// The kernel's NACK of `errno` to an rtnetlink request.
fn nack(errno: i32) -> rtnetlink::Error {
    rtnetlink::Error::NetlinkError(nack_message(errno))
}

/// The kernel's NACK of `errno` to an nl80211 request.
fn nl80211_nack(errno: i32) -> Nl80211Error {
    Nl80211Error::NetlinkError {
        error: nack_message(errno),
        request: None,
    }
}

#[rstest]
#[case::enodev(nack(ENODEV), "refused", Some(ENODEV), true)]
#[case::eperm(nack(EPERM), "refused", Some(EPERM), false)]
#[case::a_failed_request(rtnetlink::Error::RequestFailed, "netlink", None, false)]
fn an_rtnetlink_error_is_the_kernels_errno_or_the_exchanges_failure_and_enodev_is_gone(
    #[case] error: rtnetlink::Error,
    #[case] kind: &str,
    #[case] errno: Option<i32>,
    #[case] is_gone: bool,
) {
    let error = refused(error);
    let refusal = if let NetlinkError::Refused(source) = &error {
        Some(source)
    } else {
        None
    };
    assert_eq!(error.kind(), kind);
    assert_eq!(refusal.and_then(io::Error::raw_os_error), errno);
    // As links.rs and metrics/netlink.rs ask: `Err(NetlinkError::Refused(e)) if gone(&e)`.
    assert_eq!(refusal.is_some_and(gone), is_gone);
}

/// A failure that [`gone`] or [`refused_as_gone`] reads.
#[derive(Debug)]
enum Failure {
    /// A refusal's errno, as an rtnetlink or a generic netlink request gives it
    /// ([`NetlinkError::Refused`]).
    Io(io::Error),
    /// nl80211's failure.
    Nl80211(Nl80211Error),
}

#[rstest]
#[case::an_enodev_refusal(Failure::Io(io::Error::from_raw_os_error(ENODEV)), true)]
#[case::an_eperm_refusal(Failure::Io(io::Error::from_raw_os_error(EPERM)), false)]
#[case::an_error_without_an_errno(Failure::Io(io::Error::other("no")), false)]
#[case::nl80211s_enodev_refusal(Failure::Nl80211(nl80211_nack(ENODEV)), true)]
#[case::nl80211s_eperm_refusal(Failure::Nl80211(nl80211_nack(EPERM)), false)]
#[case::nl80211s_failed_request(
    Failure::Nl80211(Nl80211Error::RequestFailed("no".to_owned())),
    false
)]
fn a_refusal_is_gone_if_it_says_the_interface_asked_about_is_not_there(
    #[case] failure: Failure,
    #[case] expected: bool,
) {
    let is_gone = match &failure {
        Failure::Io(error) => gone(error),
        Failure::Nl80211(error) => refused_as_gone(error),
    };
    assert_eq!(is_gone, expected, "{failure:?}");
}
