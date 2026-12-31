// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The bodies of the daemons' Unix-socket HTTP APIs (ADR-014, 07 §7, ADR-177): requests, replies
//! and event payloads, one module per daemon, starting with radiod's ([`radiod`]).
//!
//! Wire types, not domain types (ADR-177 item 2): a server builds them from its own values with
//! functions in its shell, so nothing here names the validator's types, and a client converts what
//! it uses into domain types where they enter (AGENTS.md *Parse at the boundary*). Every daemon
//! and client on a node is built from one revision (07 §5), so there is one format and no
//! compatibility layer (ADR-177 item 4): parsing refuses an unknown key and a missing one (an
//! optional value is `null`), and golden JSON files pin each body. The servers' and the clients'
//! tests take those files from `fixtures` and build values with `testing` (feature `test-util`).
//!
//! skein-common's types derive no `Serialize`: a body writes them as their text forms (ADR-094),
//! so the crate whose every edit rebuilds the workspace gets no wire format (ADR-177).
//!
//! Pure and synchronous: no async runtime, sockets, files or clock, and only the dependencies on
//! its list in `nix/rust.nix` (`checks.crate-deps`). No type here holds a secret (ADR-182 item 3).

#[cfg(any(test, feature = "test-util"))]
pub mod fixtures;
pub mod label;
mod nullable;
mod per_band;
pub mod radiod;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
mod text;

pub use label::{Label, LabelError};
