// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the error chain: each source after its error, on one line.

use rstest::rstest;
use thiserror::Error;

use super::*;

#[derive(Debug, Error)]
#[error("writing run.toml")]
struct Write(#[source] Disk);

#[derive(Debug, Error)]
#[error("the disk")]
struct Disk(#[source] Full);

#[derive(Debug, Error)]
#[error("no space left")]
struct Full;

#[rstest]
#[case::an_error_with_two_sources(
    &Write(Disk(Full)),
    "writing run.toml: the disk: no space left"
)]
#[case::an_error_with_one_source(&Disk(Full), "the disk: no space left")]
#[case::an_error_without_a_source(&Full, "no space left")]
fn an_error_is_displayed_with_each_of_its_sources_after_a_colon(
    #[case] error: &(dyn Error + 'static),
    #[case] expected: &str,
) {
    assert_eq!(ErrorChain(error).to_string(), expected);
}

#[test]
fn no_kind_has_no_text_form_and_parses_none() {
    crate::testing::assert_text_forms::<NoKind>(&[]);
    assert_eq!(
        "task-failed".parse::<NoKind>(),
        Err(UnknownName::of::<NoKind>("task-failed"))
    );
}
