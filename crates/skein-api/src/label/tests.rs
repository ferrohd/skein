// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use rstest::rstest;

use super::*;

#[rstest]
#[case::one_word("run")]
#[case::words_joined_by_dashes("tx-power-below-minimum")]
#[case::digits_in_a_word("a16-failed")]
#[case::a_word_of_digits("mesh-5")]
fn a_kind_label_is_a_label(#[case] text: &str) {
    assert_eq!(Label::new(text).map(String::from), Ok(text.to_owned()));
}

#[rstest]
#[case::empty("")]
#[case::uppercase("Run")]
#[case::a_space("run now")]
#[case::an_underscore("run_now")]
#[case::a_leading_dash("-run")]
#[case::a_trailing_dash("run-")]
#[case::two_dashes("run--now")]
#[case::non_ascii("ün")]
#[case::a_message("band is down.")]
fn other_text_is_refused(#[case] text: &str) {
    assert_eq!(Label::new(text), Err(LabelError(text.to_owned())));
}

#[test]
fn a_label_is_a_json_string_and_parses_back() {
    let label = Label::new("nothing-to-do").expect("a label");
    let json = serde_json::to_string(&label).expect("serializes");
    assert_eq!(json, r#""nothing-to-do""#);
    assert_eq!(serde_json::from_str::<Label>(&json).ok(), Some(label));
}

#[test]
fn json_that_is_not_a_label_is_refused() {
    let error = serde_json::from_str::<Label>(r#""Nothing to do""#).expect_err("not a label");
    assert!(
        error.to_string().contains("is not lowercase words"),
        "{error}"
    );
}
