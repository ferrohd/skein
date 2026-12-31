// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the radios' listing from sysfs.

use rstest::rstest;

use super::*;

fn radio(dir: &Path, name: &str, address: &str) {
    fs::create_dir(dir.join(name)).expect("radio directory");
    fs::write(dir.join(name).join("macaddress"), format!("{address}\n")).expect("address");
}

#[test]
fn radios_are_listed_with_their_permanent_address_and_odd_ones_left_out_with_why() {
    let dir = tempfile::tempdir().expect("temporary directory");
    radio(dir.path(), "skein-7-mesh5", "02:73:00:07:00:05");
    radio(dir.path(), "skein-7-mesh24", "02:73:00:07:00:24");
    radio(dir.path(), "phy 9", "02:73:00:09:00:24");
    radio(dir.path(), "phy10", "not an address");
    let listing = list(dir.path()).expect("listed");
    let found: Vec<(String, String)> = listing
        .radios
        .iter()
        .map(|r| (r.name.to_string(), r.address.to_string()))
        .collect();
    assert_eq!(
        found,
        [
            ("skein-7-mesh24".to_owned(), "02:73:00:07:00:24".to_owned()),
            ("skein-7-mesh5".to_owned(), "02:73:00:07:00:05".to_owned()),
        ]
    );
    let mut left_out: Vec<String> = listing.left_out.iter().map(ToString::to_string).collect();
    left_out.sort();
    assert_eq!(
        left_out,
        [
            "\"phy 9\" is not one word of ASCII letters, digits, `.`, `_` and `-`",
            "phy10's address",
        ]
    );
}

#[rstest]
#[case::the_kernels_name("phy0", true)]
#[case::skeins_name("skein-7-mesh24", true)]
#[case::a_dot_and_an_underscore("a.b_c", true)]
#[case::empty("", false)]
#[case::a_space("phy 9", false)]
#[case::a_semicolon("x;rm", false)]
#[case::a_command_substitution("$(id)", false)]
#[case::a_newline("phy\n0", false)]
#[case::an_equals_sign("phy=0", false)]
#[case::a_letter_outside_ascii("é", false)]
fn a_wiphy_name_is_one_word_for_a_shell(#[case] name: &str, #[case] valid: bool) {
    assert_eq!(WiphyName::try_from(OsString::from(name)).is_ok(), valid);
}

#[test]
fn a_missing_directory_is_an_error_naming_it() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let missing = dir.path().join("ieee80211");
    let error = list(&missing).expect_err("no directory");
    assert_eq!(error.path, missing);
    assert_eq!(error.source.kind(), io::ErrorKind::NotFound);
}
