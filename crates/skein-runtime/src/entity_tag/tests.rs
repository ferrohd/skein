// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::*;

#[rstest]
#[case::a_revision("\"9f86d081\"")]
#[case::empty("\"\"")]
fn a_strong_tag_is_accepted(#[case] text: &str) {
    let tag = text.parse::<StrongETag>();
    assert_eq!(
        tag.map(ETag::from),
        Ok(text.parse::<ETag>().expect("an ETag"))
    );
}

#[rstest]
#[case::weak("W/\"9f86d081\"", ETagError::Weak)]
#[case::unquoted("9f86d081", ETagError::Malformed)]
#[case::any("*", ETagError::Malformed)]
#[case::empty("", ETagError::Malformed)]
#[case::a_quote_inside("\"9f\"86\"", ETagError::Malformed)]
fn a_text_that_is_no_strong_tag_is_refused(#[case] text: &str, #[case] error: ETagError) {
    assert_eq!(text.parse::<StrongETag>(), Err(error));
}

#[test]
fn entity_tag_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<ETagErrorKind>(&["malformed-entity-tag", "weak-entity-tag"]);
}

proptest! {
    /// Every quoted string of RFC 9110's tag characters (`etagc`, ASCII) is a strong tag, and
    /// with `W/` before it a weak one.
    #[test]
    fn every_quoted_tag_is_strong_and_weak_with_its_prefix(opaque in "[!#-~]{0,16}") {
        let strong = format!("\"{opaque}\"");
        prop_assert!(strong.parse::<StrongETag>().is_ok(), "{strong}");
        prop_assert_eq!(format!("W/{strong}").parse::<StrongETag>(), Err(ETagError::Weak));
    }
}
