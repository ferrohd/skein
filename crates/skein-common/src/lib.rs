// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared Skein code (07 §6.3).
//!
//! Grows with the backlog: regulatory profile data (S1.04a), node configuration (S1.04b),
//! `chan-seq-v1` (S1.05), identities and addressing (S1.06), TX power formula (S1.07), the
//! ChaCha20 keystream `chan-seq-v1` and the simulator's `sim-rng-v1` share, the MTUs of the
//! mesh points and the mesh's IP link (04 §4.3), the macros of the newtypes (S2.33), and an
//! error's display with its sources (S2.42).
//!
//! Pure and synchronous (ADR-075): no async runtime, HTTP, protobuf, netlink, GStreamer or systemd,
//! and only the dependencies listed in `nix/rust.nix` (`checks.crate-deps`). Code shared by the daemons
//! (supervision, watchdog, Unix-socket HTTP, metrics) belongs in `skein-runtime`.
//!
//! Other crates' tests take its fixtures from `fixtures` and build its values with `testing`
//! (feature `test-util`).

pub mod chan_seq;
pub mod config;
pub mod error;
#[cfg(any(test, feature = "test-util"))]
pub mod fixtures;
pub mod identity;
pub mod keystream;
pub mod mtu;
pub mod name;
pub mod newtype;
pub mod non_empty;
pub mod regulatory;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
pub mod tx_power;
pub mod units;

/// Version of the Skein software, shared by all crates (07 §10).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the expansions of the [`newtype`] macros name, so a crate that uses them needs no
/// dependency of its own (`macro-private-helpers`): not an API of its own.
#[doc(hidden)]
pub mod __private {
    pub use serde;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_like() {
        assert_eq!(VERSION.split('.').count(), 3);
    }
}
