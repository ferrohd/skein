// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared Skein code (07 §6.3).
//!
//! Grows with the backlog: regulatory profile data (S1.04a), node configuration (S1.04b),
//! `chan-seq-v1` (S1.05), identities and addressing (S1.06), TX power formula (S1.07), the
//! ChaCha20 keystream `chan-seq-v1` and the simulator's `sim-rng-v1` share, the MTUs of the
//! mesh points and the mesh's IP link (04 §4.3), an error's display with its sources (S2.42), and
//! the radio vocabulary that pure cores, adapter crates and the simulator share ([`radio`],
//! ADR-178 item 4): bands and mounting, profile names, regulatory domains and TX levels,
//! frequencies and channels, what the kernel reports of a link, and 04 §9's multicast groups and
//! ports.
//!
//! Its modules fall into the crates ADR-190 splits it into: the shared types (`name`, `error`,
//! `non_empty`, `units`, `mtu`, `testing`, `radio`, `identity`), which name no other module; the
//! node settings (`settings`) and the profile data (`regulatory`), which name only the shared
//! types; the mesh passphrase (`passphrase`), which names nothing else of the crate; and the
//! validator (`config`, `tx_power`, `chan_seq`, `keystream`, `node_id`, `fixtures`).
//!
//! Pure and synchronous (ADR-075): no async runtime, HTTP, protobuf, netlink, GStreamer or systemd,
//! and only the dependencies listed in `nix/rust.nix` (`checks.crate-deps`). Code shared by the daemons
//! (supervision, watchdog, Unix-socket HTTP, metrics) belongs in `skein-runtime`.
//!
//! Other crates' tests take its fixtures from `fixtures`, build its shared values with `testing`
//! and the TX power formula's with `tx_power::testing` (feature `test-util`).

pub mod chan_seq;
pub mod config;
pub mod error;
#[cfg(any(test, feature = "test-util"))]
pub mod fixtures;
pub mod identity;
pub mod keystream;
pub mod mtu;
pub mod name;
pub mod node_id;
pub mod non_empty;
pub mod passphrase;
pub mod radio;
pub mod regulatory;
pub mod settings;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
pub mod tx_power;
pub mod units;

/// Version of the Skein software, shared by all crates (07 §10).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_like() {
        assert_eq!(VERSION.split('.').count(), 3);
    }
}
