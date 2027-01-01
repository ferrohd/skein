// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of an interface's name: what the kernel takes, in ASCII.

use rstest::rstest;

use super::*;

#[rstest]
#[case::usb0("usb0", true)]
#[case::eth0("eth0", true)]
#[case::fifteen_bytes("fifteen-bytes-x", true)]
#[case::three_dots("...", true)]
#[case::sixteen_bytes("sixteen-bytes-xx", false)]
#[case::nothing("", false)]
#[case::a_dot(".", false)]
#[case::two_dots("..", false)]
#[case::a_slash("a/b", false)]
#[case::a_colon("a:b", false)]
#[case::a_space("a b", false)]
#[case::a_tab("a\tb", false)]
#[case::a_nul("a\0b", false)]
#[case::a_letter_past_ascii("bàd", false)]
fn an_interface_name_is_what_the_kernel_takes_in_ascii(#[case] name: &str, #[case] valid: bool) {
    assert_eq!(is_interface_name(name.as_bytes()), valid);
}
