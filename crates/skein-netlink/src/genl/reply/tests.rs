// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a reply's reader: each reason a reply is not what was asked has its kind.

use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::*;
use crate::genl::testing::TestFamily;
use crate::genl::{Attribute, AttributeType, Command};

/// The command the replies below answer.
const COMMAND: Command<TestFamily> = Command::new(2);
/// Another.
const ANOTHER: Command<TestFamily> = Command::new(3);
/// The `u32` attribute they must have.
const ATTRIBUTE: AttributeType<TestFamily> = AttributeType::new(7);

/// [`ATTRIBUTE`] of `reply`, read as a reply to [`COMMAND`] that must have it.
fn required_u32(reply: &Message<TestFamily>) -> Result<u32, ReplyError> {
    Reader::of(reply, COMMAND)?.required(ATTRIBUTE, Reader::u32)
}

#[rstest]
#[case::a_reply_to_another_command(
    Message::new(ANOTHER, vec![Attribute::u32(ATTRIBUTE, 1)]),
    Err(ReplyErrorKind::Command)
)]
#[case::a_reply_without_the_attribute(
    Message::new(COMMAND, Vec::new()),
    Err(ReplyErrorKind::Missing)
)]
#[case::a_two_byte_u32(
    Message::new(COMMAND, vec![Attribute::of(ATTRIBUTE, vec![1, 2])]),
    Err(ReplyErrorKind::Malformed)
)]
#[case::the_attribute(Message::new(COMMAND, vec![Attribute::u32(ATTRIBUTE, 1)]), Ok(1))]
fn a_reply_is_read_or_refused_with_the_kind_of_its_reason(
    #[case] reply: Message<TestFamily>,
    #[case] expected: Result<u32, ReplyErrorKind>,
) {
    assert_eq!(required_u32(&reply).map_err(|e| e.kind()), expected);
}

#[test]
fn the_kinds_of_reply_errors_print_as_their_labels_and_parse_back() {
    assert_text_forms::<ReplyErrorKind>(&[
        "reply-command",
        "reply-attribute-missing",
        "reply-attribute-malformed",
    ]);
}
