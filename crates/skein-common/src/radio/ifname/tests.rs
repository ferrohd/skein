// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of an interface's name: what the kernel takes, in ASCII, and why the rest is refused.

use proptest::prelude::*;
use rstest::rstest;

use super::*;
use crate::testing::assert_text_forms;

#[rstest]
#[case::usb0("usb0", Ok(()))]
#[case::eth0("eth0", Ok(()))]
#[case::fifteen_bytes("fifteen-bytes-x", Ok(()))]
#[case::three_dots("...", Ok(()))]
#[case::sixteen_bytes("sixteen-bytes-xx", Err(IfNameErrorKind::TooLong))]
#[case::nothing("", Err(IfNameErrorKind::Empty))]
#[case::a_dot(".", Err(IfNameErrorKind::Dots))]
#[case::two_dots("..", Err(IfNameErrorKind::Dots))]
#[case::a_slash("a/b", Err(IfNameErrorKind::Byte))]
#[case::a_colon("a:b", Err(IfNameErrorKind::Byte))]
#[case::a_space("a b", Err(IfNameErrorKind::Byte))]
#[case::a_tab("a\tb", Err(IfNameErrorKind::Byte))]
#[case::a_nul("a\0b", Err(IfNameErrorKind::Byte))]
#[case::a_letter_past_ascii("bàd", Err(IfNameErrorKind::Byte))]
fn an_interface_name_is_what_the_kernel_takes_in_ascii(
    #[case] name: &str,
    #[case] expected: Result<(), IfNameErrorKind>,
) {
    let parsed = IfName::try_from(name);
    assert_eq!(parsed.map(drop).map_err(|e| e.kind()), expected);
    assert_eq!(name.parse::<IfName>(), parsed);
}

#[rstest]
#[case::one_byte("a")]
#[case::usb0("usb0")]
#[case::fifteen_bytes("fifteen-bytes-x")]
fn a_name_read_at_runtime_is_the_text_it_was_read_from(#[case] name: &str) {
    let parsed = IfName::try_from(name).expect("an interface name");
    assert_eq!(parsed.as_str(), name);
    assert_eq!(parsed.to_string(), name);
    assert_eq!(format!("{parsed:?}"), format!("IfName({name:?})"));
}

#[test]
fn a_constant_name_equals_the_same_name_read_at_runtime() {
    const USB0: IfName = IfName::new("usb0");
    assert_eq!(IfName::try_from("usb0"), Ok(USB0));
    assert_ne!(IfName::try_from("usb"), Ok(USB0));
}

#[rstest]
#[case::too_long("sixteen-bytes-xx", IfNameError::TooLong(16))]
#[case::a_colon("a:b", IfNameError::Byte(b':'))]
#[case::the_first_bad_byte("a b/c", IfNameError::Byte(b' '))]
#[case::the_length_before_the_bytes("sixteen/bytes/xx", IfNameError::TooLong(16))]
fn a_refused_name_says_what_the_kernel_would_refuse(
    #[case] name: &str,
    #[case] error: IfNameError,
) {
    assert_eq!(IfName::try_from(name), Err(error));
}

/// Whether the kernel's `dev_valid_name` takes `name` and it is ASCII: the rule said once more, as
/// the property below's oracle.
fn is_interface_name(name: &str) -> bool {
    (1..IFNAMSIZ).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'/' && byte != b':')
        && name != "."
        && name != ".."
}

proptest! {
    #[test]
    fn a_name_the_kernel_takes_in_ascii_reads_back_and_any_other_is_refused(
        // Printable ASCII but `/` and `:`, of every length to 15 and a few past it, and any text.
        name in prop_oneof!["[!-.0-9;-~]{1,15}", "[!-.0-9;-~]{16,20}", any::<String>()],
    ) {
        match IfName::try_from(name.as_str()) {
            Ok(parsed) => {
                prop_assert!(is_interface_name(&name), "{name:?} taken");
                prop_assert_eq!(parsed.as_str(), name.as_str());
            }
            Err(_) => prop_assert!(!is_interface_name(&name), "{name:?} refused"),
        }
    }
}

#[test]
fn every_kind_of_refused_name_has_its_label() {
    assert_text_forms::<IfNameErrorKind>(&[
        "interface-name-empty",
        "interface-name-too-long",
        "interface-name-dots",
        "interface-name-byte",
    ]);
}
