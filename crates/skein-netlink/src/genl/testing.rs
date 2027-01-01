// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The codec's helpers for tests, this crate's and other crates' (feature `test-util`, exported by
//! `testing`): recorded replies, their bytes changed, and the bytes and header a message goes out
//! with. No binary compiles it.

use netlink_packet_core::{EmitWriter, ParseableParametrized as _};
use netlink_packet_generic::{GenlFamily as _, GenlHeader, GenlMessage};

use super::{Command, Family, Message, Payload};

/// A reply as the kernel sent it, written in hex: its generic netlink header (command, version, two
/// reserved bytes), then its attributes. For the tests that replay recorded replies.
///
/// # Panics
/// If `reply` is not hex, has no header or holds no attributes: at the caller's line.
#[track_caller]
#[must_use]
pub fn recorded<F>(reply: &str) -> Message<F> {
    let bytes = recorded_bytes(reply);
    let Some(([cmd, version, _, _], attributes)) = bytes.split_first_chunk::<4>() else {
        panic!("a reply starts with its 4-byte generic netlink header");
    };
    let header = GenlHeader {
        cmd: *cmd,
        version: *version,
    };
    match Payload::parse_with_param(attributes, header) {
        Ok(Payload(message)) => message,
        Err(e) => panic!("a reply: {e}"),
    }
}

/// The bytes of `text`, hex digits with whitespace anywhere between them: a reply as [`recorded`]
/// takes it, or bytes as a standard prints them.
///
/// # Panics
/// If `text` is not hex: at the caller's line.
#[track_caller]
#[must_use]
pub fn recorded_bytes(text: &str) -> Vec<u8> {
    let digits: String = text.split_whitespace().collect();
    match hex::decode(digits) {
        Ok(bytes) => bytes,
        Err(e) => panic!("hex: {e}"),
    }
}

/// The reply to `command` whose attributes are `bytes`, what follows its generic netlink header;
/// `None` if they are no attributes.
#[must_use]
pub fn reply_of<F>(command: Command<F>, bytes: &[u8]) -> Option<Message<F>> {
    let header = GenlHeader {
        cmd: command.number(),
        version: 1,
    };
    Payload::parse_with_param(bytes, header)
        .ok()
        .map(|Payload(message)| message)
}

/// `bytes` with a few of them changed, and maybe cut: a reply almost as the kernel sent it.
///
/// # Panics
/// If `bytes` is empty: it has no byte to change.
pub fn changed(bytes: Vec<u8>) -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
    use proptest::prelude::*;
    let length = bytes.len();
    (
        prop::collection::vec((0..length, any::<u8>()), 1..8),
        prop::option::of(0..length),
    )
        .prop_map(move |(changes, cut)| {
            let mut changed = bytes.clone();
            // Every `at` is below `length`, so each change finds its byte.
            for (at, byte) in changes {
                if let Some(slot) = changed.get_mut(at) {
                    *slot = byte;
                }
            }
            changed.truncate(cut.unwrap_or(length));
            changed
        })
}

/// An attribute's header: length with the 4-byte header, and type. For the tests that check a
/// request's bytes.
///
/// # Panics
/// If the attribute is longer than a header can say: at the caller's line.
#[track_caller]
#[must_use]
pub fn header(value_len: u16, kind: u16) -> Vec<u8> {
    let Some(len) = value_len.checked_add(4) else {
        panic!("a short attribute");
    };
    [len.to_ne_bytes(), kind.to_ne_bytes()].concat()
}

/// The attributes of `message`, as they go out after its generic netlink header.
///
/// # Panics
/// If they cannot be emitted: at the caller's line.
#[track_caller]
#[must_use]
pub fn emitted<F>(message: &Message<F>) -> Vec<u8> {
    let mut buffer = Vec::new();
    if let Err(e) = message.emit_attributes(&mut EmitWriter::new(&mut buffer)) {
        panic!("emitted: {e}");
    }
    buffer
}

/// The generic netlink header of a request ([`header_of`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestHeader {
    /// Its family's name, which the kernel resolves to the family's ID.
    pub family: &'static str,
    /// Its command.
    pub command: u8,
    /// Its family's version.
    pub version: u8,
}

/// The generic netlink header `request` goes out with.
#[must_use]
pub fn header_of<F: Family>(request: Message<F>) -> RequestHeader {
    let genl = GenlMessage::from_payload(Payload(request));
    RequestHeader {
        family: Payload::<F>::family_name(),
        command: genl.header.cmd,
        version: genl.header.version,
    }
}

/// A family of the codec's own tests: the codec reads and writes any family's messages alike.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct TestFamily;

#[cfg(test)]
impl super::Family for TestFamily {
    const NAME: &'static str = "test";
    const VERSION: u8 = 1;
}
