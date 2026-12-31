// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The bodies of the daemons' Unix-socket HTTP APIs (ADR-014, 07 §7, ADR-177): requests, replies
//! and event payloads, one module per daemon, starting with radiod's ([`radiod`]).
//!
//! Each body keeps its own shape and holds the domain's own enums and values, never a copy of one
//! (ADR-198 item 3): a server builds a body from the domain's types with the `From` impls next to
//! it, and a client converts what it uses where it enters (AGENTS.md *Parse at the boundary*).
//! Every daemon and client on a node is built from one revision (07 §5), so there is one format
//! and no compatibility layer (ADR-177 item 4): parsing refuses an unknown key and a missing one
//! (an optional value is `null`), and golden JSON files pin each body. The servers' and the
//! clients' tests take those files from `fixtures` and build values with `testing` (feature
//! `test-util`).
//!
//! The domain's enums, skein-common's and the validator's, derive no `Serialize`: a body writes
//! and reads them by their text forms (ADR-094, `crate::text`), so the domain gets no wire format
//! (ADR-177, ADR-198).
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
