// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the netlink error: rtnetlink's and nl80211's errors read as the kernel's refusal, with
//! its errno, or the exchange's failure, the refusals that say the interface is gone, and each
//! error's kind.

use std::io;

use genetlink::GenetlinkError;
use netlink_packet_core::ErrorMessage;
use nix::libc::{ENODEV, EPERM};
use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::assert_text_forms;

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

/// The errno of `error` if it is a refusal, and whether it says the interface is gone, as links.rs
/// and metrics/netlink.rs ask: `Err(NetlinkError::Refused(GONE))`.
fn refusal(error: &NetlinkError) -> (Option<Errno>, bool) {
    let errno = if let NetlinkError::Refused(errno) = error {
        Some(*errno)
    } else {
        None
    };
    (errno, matches!(error, NetlinkError::Refused(GONE)))
}

#[rstest]
#[case::enodev(nack(ENODEV), NetlinkErrorKind::Refused, Some(ENODEV), true)]
#[case::eperm(nack(EPERM), NetlinkErrorKind::Refused, Some(EPERM), false)]
#[case::a_failed_request(
    rtnetlink::Error::RequestFailed,
    NetlinkErrorKind::Netlink,
    None,
    false
)]
fn an_rtnetlink_error_is_the_kernels_errno_or_the_exchanges_failure_and_enodev_is_gone(
    #[case] error: rtnetlink::Error,
    #[case] kind: NetlinkErrorKind,
    #[case] errno: Option<i32>,
    #[case] is_gone: bool,
) {
    let error = NetlinkError::from(error);
    assert_eq!(error.kind(), kind);
    assert_eq!(refusal(&error), (errno.map(Errno::from_raw), is_gone));
}

#[rstest]
#[case::nl80211s_enodev_refusal(
    nl80211_nack(ENODEV),
    NetlinkErrorKind::Refused,
    Some(ENODEV),
    true
)]
#[case::nl80211s_eperm_refusal(nl80211_nack(EPERM), NetlinkErrorKind::Refused, Some(EPERM), false)]
#[case::nl80211s_failed_request(
    Nl80211Error::RequestFailed("no".to_owned()),
    NetlinkErrorKind::Netlink,
    None,
    false
)]
fn an_nl80211_error_is_the_kernels_errno_or_wl_nl80211s_failure_and_enodev_is_gone(
    #[case] error: Nl80211Error,
    #[case] kind: NetlinkErrorKind,
    #[case] errno: Option<i32>,
    #[case] is_gone: bool,
) {
    let error = NetlinkError::from(error);
    assert_eq!(error.kind(), kind);
    assert_eq!(refusal(&error), (errno.map(Errno::from_raw), is_gone));
}

#[rstest]
#[case::a_refusal(NetlinkError::Refused(Errno::EPERM), NetlinkErrorKind::Refused)]
#[case::a_socket(
    NetlinkError::Socket(NetlinkSocket::Route, io::Error::from(io::ErrorKind::PermissionDenied)),
    NetlinkErrorKind::Socket
)]
#[case::a_generic_socket(
    NetlinkError::GenericSocket(GenetlinkError::NoMessageReceived),
    NetlinkErrorKind::Socket
)]
#[case::a_generic_request(
    NetlinkError::Genetlink(GenetlinkError::NoMessageReceived),
    NetlinkErrorKind::Netlink
)]
#[case::an_nl80211_request(
    NetlinkError::Nl80211(Box::new(Nl80211Error::RequestFailed("no".to_owned()))),
    NetlinkErrorKind::Netlink
)]
#[case::an_rtnetlink_exchange(
    NetlinkError::Rtnetlink(Box::new(rtnetlink::Error::RequestFailed)),
    NetlinkErrorKind::Netlink
)]
#[case::no_reply(NetlinkError::NoReply, NetlinkErrorKind::NoReply)]
fn every_netlink_error_has_the_kind_a_count_tells_it_by(
    #[case] error: NetlinkError,
    #[case] kind: NetlinkErrorKind,
) {
    assert_eq!(error.kind(), kind, "{error:?}");
}

proptest! {
    #[test]
    fn any_nack_is_the_kernels_refusal_with_its_errno_from_either_crate(code in i32::MIN..0) {
        let expected = errno(code);
        let nack = ErrorMessage::new(code, Vec::new(), Vec::new());
        let rtnetlink = NetlinkError::from(rtnetlink::Error::NetlinkError(nack.clone()));
        let nl80211 = NetlinkError::from(Nl80211Error::NetlinkError { error: nack, request: None });
        prop_assert!(matches!(rtnetlink, NetlinkError::Refused(errno) if errno == expected));
        prop_assert!(matches!(nl80211, NetlinkError::Refused(errno) if errno == expected));
    }
}

#[test]
fn the_kinds_of_netlink_errors_print_as_their_labels_and_parse_back() {
    assert_text_forms::<NetlinkErrorKind>(&["refused", "socket", "netlink", "no-reply"]);
}

#[rstest]
// A NACK's code and a dump's end's carry the errno negated; a malformed `i32::MIN` saturates.
#[case::enodev(-19, Errno::ENODEV)]
#[case::eintr(-4, Errno::EINTR)]
#[case::positive_as_given(1, Errno::EPERM)]
#[case::the_least_code(i32::MIN, Errno::UnknownErrno)]
fn a_code_is_the_errno_it_carries_negated(#[case] code: i32, #[case] expected: Errno) {
    assert_eq!(errno(code), expected);
}
