// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Shared Skein code (07 §6.3).
//!
//! Grows with the backlog: configuration schema and validation (S1.04), `chan-seq-v1` (S1.05),
//! identities and addressing (S1.06), TX power formula (S1.07), IPC, metrics and watchdog helpers.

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
