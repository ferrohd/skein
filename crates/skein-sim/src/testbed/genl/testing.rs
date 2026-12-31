// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use netlink_packet_core::{Emitable as _, ParseableParametrized as _};
use netlink_packet_generic::GenlHeader;

use super::Message;

/// A reply as the kernel sent it, written in hex: its generic netlink header (command, version, two
/// reserved bytes), then its attributes. For the tests that replay recorded replies.
pub(crate) fn recorded<F>(reply: &str) -> Message<F> {
    let bytes = recorded_bytes(reply);
    let header = GenlHeader {
        cmd: bytes[0],
        version: bytes[1],
    };
    Message::parse_with_param(&bytes[4..], header).expect("a reply")
}

/// The bytes of `text`, hex digits with whitespace anywhere between them: a reply as [`recorded`]
/// takes it, or bytes as a standard prints them.
pub(crate) fn recorded_bytes(text: &str) -> Vec<u8> {
    let digits: String = text.split_whitespace().collect();
    hex::decode(digits).expect("hex")
}

/// The reply to `command` whose attributes are `bytes`, what follows its generic netlink header;
/// `None` if they are no attributes.
pub(crate) fn reply_of<F>(command: u8, bytes: &[u8]) -> Option<Message<F>> {
    let header = GenlHeader {
        cmd: command,
        version: 1,
    };
    Message::parse_with_param(bytes, header).ok()
}

/// `bytes` with a few of them changed, and maybe cut: a reply almost as the kernel sent it.
pub(crate) fn changed(bytes: Vec<u8>) -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
    use proptest::prelude::*;
    let length = bytes.len();
    (
        prop::collection::vec((0..length, any::<u8>()), 1..8),
        prop::option::of(0..length),
    )
        .prop_map(move |(changes, cut)| {
            let mut changed = bytes.clone();
            for (at, byte) in changes {
                changed[at] = byte;
            }
            changed.truncate(cut.unwrap_or(length));
            changed
        })
}

/// An attribute's header: length with the 4-byte header, and type. For the tests that check a
/// request's bytes.
pub(crate) fn header(value_len: u16, kind: u16) -> Vec<u8> {
    let len = value_len.checked_add(4).expect("a short attribute");
    [len.to_ne_bytes(), kind.to_ne_bytes()].concat()
}

/// The attributes of `message`, as they go out after its generic netlink header.
pub(crate) fn emitted<F>(message: &Message<F>) -> Vec<u8> {
    let mut buffer = Vec::new();
    message.emit(&mut buffer).expect("emitted");
    buffer
}
