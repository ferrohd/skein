// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared Skein code (07 §6.3).
//!
//! Grows with the backlog: identities and addressing (S1.06), the MTUs of the mesh points and the
//! mesh's IP link (04 §4.3), an error's display with its sources (S2.42), and the radio vocabulary
//! that pure cores, adapter crates and the simulator share ([`radio`], ADR-178 item 4): bands and
//! mounting, profile names, regulatory domains and TX levels, frequencies and channels, what the
//! kernel reports of a link, and 04 §9's multicast groups and ports.
//!
//! It holds the shared types alone (ADR-190 item 1): `name`, `error`, `non_empty`, `units`, `mtu`,
//! `testing`, `radio` and `identity`. No file I/O, hashing, file format or secret: the profile data
//! is skein-profiles, the node settings skein-settings, the validator skein-config, the mesh
//! passphrase skein-passphrase.
//!
//! Pure and synchronous (ADR-075): no async runtime, HTTP, protobuf, netlink, GStreamer or
//! systemd, and only the dependencies listed in `nix/rust.nix` (`checks.crate-deps`). Code shared
//! by the daemons (supervision, watchdog, Unix-socket HTTP, metrics) belongs in `skein-runtime`.
//!
//! Other crates' tests build its shared values with `testing` (feature `test-util`).

pub mod error;
pub mod identity;
pub mod mtu;
pub mod name;
pub mod non_empty;
pub mod radio;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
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
