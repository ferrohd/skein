// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The typed numbers `checks.header-numbers` must refuse (default.nix lists its problems, in order): every one here but
//! the first. Never compiled; the test-only files beside it hold typed numbers the check leaves alone.

use skein_netlink::batman::Batadv;
use skein_netlink::genl::{Attribute, AttributeType, Command, Message};

/// `BATADV_CMD_GET_ORIGINATORS`: cited and named as it is, so checked.
const BATADV_CMD_GET_ORIGINATORS: Command<Batadv> = Command::new(8, "BATADV_CMD_GET_ORIGINATORS");
/// The originators, without the C name whose number the check would assert.
const ORIGINATORS: Command<Batadv> = Command::new(8, "BATADV_CMD_GET_ORIGINATORS");
/// `BATADV_ATTR_THROUGHPUT`, named as another attribute.
const BATADV_ATTR_THROUGHPUT: AttributeType<Batadv> = AttributeType::new(26, "BATADV_ATTR_TQ");

/// A request whose command and attribute are made inline, the attribute's with a turbofish.
fn request() -> Message<Batadv> {
    let ifindex = AttributeType::<Batadv>::new(3, "BATADV_ATTR_MESH_IFINDEX");
    Message::new(
        Command::new(9, "BATADV_CMD_GET_NEIGHBORS"),
        vec![Attribute::u32(ifindex, 7)],
    )
}

/// std's command, of one argument, is no typed number; nor is one in a comment, a doc test or a
/// string:
///
/// ```
/// let _ = AttributeType::new(3, "BATADV_ATTR_MESH_IFINDEX");
/// ```
fn process() -> std::process::Command {
    // Command::new(9, "BATADV_CMD_GET_NEIGHBORS")
    let _ = "AttributeType::new(3, \"BATADV_ATTR_MESH_IFINDEX\")";
    std::process::Command::new("true")
}

/// genl's `new` as a function value, and as a qualified path's.
fn makers() -> (
    fn(u16, &'static str) -> AttributeType<Batadv>,
    Command<Batadv>,
) {
    (
        AttributeType::new,
        <Command<Batadv>>::new(9, "BATADV_CMD_GET_NEIGHBORS"),
    )
}

/// genl's wrappers under other names, whose `new`s the check would not see.
mod renamed {
    use skein_netlink::genl::Command as GenlCommand;
    use std::process::Command as Process;

    /// A family's attribute types under another name.
    type Attr<F> = skein_netlink::genl::AttributeType<F>;

    /// std's command, renamed, is none of genl's.
    fn process() -> Process {
        Process::new("true")
    }
}

mod process;
#[cfg(test)]
mod tests;
