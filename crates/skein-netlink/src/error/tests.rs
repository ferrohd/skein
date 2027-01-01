// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the netlink error: rtnetlink's and nl80211's errors read as the kernel's refusal, with
//! its errno, or the exchange's failure, the refusals that say the interface is gone, and each
//! error's kind.

use std::collections::BTreeSet;
use std::error::Error;
use std::iter;

use nix::libc::{ENODEV, EPERM};
use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::assert_text_forms;
use strum::VariantArray;

use super::*;
use crate::batman::BatmanErrorKind;
use crate::genl::ReplyErrorKind;
use crate::nl80211::{NoChannelMaxKind, StationErrorKind};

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
    NetlinkErrorKind::Exchange,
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
    NetlinkErrorKind::Exchange,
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

/// The text of `error` and of each of its sources, outermost first: what the log writes of it.
fn chain(error: &(dyn Error + 'static)) -> Vec<String> {
    iter::successors(Some(error), |&e| e.source())
        .map(ToString::to_string)
        .collect()
}

#[rstest]
#[case::a_route_socket(
    NetlinkError::socket(NetlinkSocket::Route, io::Error::other("no sockets left")),
    &["opening a rtnetlink socket", "no sockets left"]
)]
#[case::a_descriptor_not_duplicated(
    NetlinkError::socket(NetlinkSocket::Generic, io::Error::other("no descriptors left")),
    &["opening a generic netlink socket", "no descriptors left"]
)]
#[case::genetlinks_socket(
    NetlinkError::generic_socket(GenetlinkError::NoMessageReceived),
    &[
        "opening a generic netlink socket",
        &GenetlinkError::NoMessageReceived.to_string(),
    ]
)]
#[case::a_generic_request(
    NetlinkError::genetlink(GenetlinkError::NoMessageReceived),
    &["a generic netlink request", &GenetlinkError::NoMessageReceived.to_string()]
)]
#[case::an_nl80211_request(
    NetlinkError::from(Nl80211Error::RequestFailed("no".to_owned())),
    &["an nl80211 request", &Nl80211Error::RequestFailed("no".to_owned()).to_string()]
)]
#[case::an_rtnetlink_exchange(
    NetlinkError::from(rtnetlink::Error::RequestFailed),
    &["rtnetlink", &rtnetlink::Error::RequestFailed.to_string()]
)]
fn a_socket_or_an_exchange_says_what_failed_and_its_crates_error_after_it(
    #[case] error: NetlinkError,
    #[case] logged: &[&str],
) {
    assert_eq!(chain(&error), logged);
}

#[test]
fn a_socket_or_an_exchange_has_its_crates_error_as_its_source_which_a_caller_can_downcast() {
    let io = NetlinkError::socket(
        NetlinkSocket::Route,
        io::Error::from(io::ErrorKind::PermissionDenied),
    );
    assert_eq!(
        Error::source(&io)
            .and_then(|e| e.downcast_ref::<io::Error>())
            .map(io::Error::kind),
        Some(io::ErrorKind::PermissionDenied)
    );
    let genetlink = NetlinkError::generic_socket(GenetlinkError::NoMessageReceived);
    assert!(
        Error::source(&genetlink)
            .and_then(|e| e.downcast_ref::<GenetlinkError>())
            .is_some_and(|e| matches!(e, GenetlinkError::NoMessageReceived))
    );
    let exchange = NetlinkError::from(rtnetlink::Error::RequestFailed);
    assert!(
        Error::source(&exchange)
            .and_then(|e| e.downcast_ref::<rtnetlink::Error>())
            .is_some_and(|e| matches!(e, rtnetlink::Error::RequestFailed))
    );
}

/// The largest errno, 4095 (`MAX_ERRNO`, include/linux/err.h): the kernel's errnos are 1 to it.
/// `checks.header-numbers` does not assert it, as it compiles uapi headers alone and err.h is not
/// one; the doc starts otherwise on purpose.
const LARGEST_ERRNO: i32 = 4095;

proptest! {
    #[test]
    fn any_nack_is_the_kernels_refusal_with_its_errno_from_either_crate(
        errno in 1..=LARGEST_ERRNO,
    ) {
        let expected = Errno::from_raw(errno);
        let rtnetlink = NetlinkError::from(nack(errno));
        let nl80211 = NetlinkError::from(nl80211_nack(errno));
        prop_assert!(matches!(rtnetlink, NetlinkError::Refused(refused) if refused == expected));
        prop_assert!(matches!(nl80211, NetlinkError::Refused(refused) if refused == expected));
    }
}

#[test]
fn the_kinds_of_netlink_errors_print_as_their_labels_and_parse_back() {
    assert_text_forms::<NetlinkErrorKind>(&[
        "refused",
        "socket",
        "netlink",
        "no-reply",
        "connection-panicked",
    ]);
}

/// The labels of every variant of the kind `K`.
fn labels<K: VariantArray + Into<&'static str> + Copy>() -> impl Iterator<Item = &'static str> {
    K::VARIANTS.iter().map(|&kind| kind.into())
}

#[test]
fn no_two_kinds_of_the_crates_errors_share_a_label() {
    let labels: Vec<&str> = labels::<NetlinkErrorKind>()
        .chain(labels::<BatmanErrorKind>())
        .chain(labels::<ReplyErrorKind>())
        .chain(labels::<StationErrorKind>())
        .chain(labels::<NoChannelMaxKind>())
        .collect();
    let distinct: BTreeSet<&str> = labels.iter().copied().collect();
    assert_eq!(distinct.len(), labels.len(), "{labels:?}");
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
