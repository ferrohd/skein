// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Golden JSON of the bodies (ADR-177 item 4): one file per body and case under
//! `tests/golden/<daemon>/`, as a server sends it and a client parses it. This crate's tests pin
//! each file to its value, both ways. The servers' and the clients' tests take the files from here
//! (feature `test-util`), never by a path into this crate.

/// radiod's bodies ([`crate::radiod`]). The configurations are the reference node with
/// the case's `node.toml` ([`crate::testing::reference_node`]); the plans of `/state` are what
/// skein-radio-core plans for them, from the readings of each case.
pub mod radiod {
    /// `GET /status` of a fresh node: no `node.toml` and no passphrase (ADR-079), so both bands are
    /// down, not provisioned, and lack all three items. skein-radiod's VM test compares its reply
    /// with it (S3.01m).
    pub const STATUS_FRESH_NODE: &str =
        include_str!("../tests/golden/radiod/status-fresh-node.json");

    /// `GET /status` of a provisioned node with no mounting: `mesh24` runs and `mesh5` is down
    /// (A1, B14).
    pub const STATUS_MOUNTING_UNSET: &str =
        include_str!("../tests/golden/radiod/status-mounting-unset.json");

    /// `GET /status` of a provisioned `ground` node: both bands run.
    pub const STATUS_GROUND: &str = include_str!("../tests/golden/radiod/status-ground.json");

    /// `GET /status` of a node whose `node.toml` radiod cannot read: both bands down, and the
    /// error (05 §5.4).
    pub const STATUS_CONFIG_UNREADABLE: &str =
        include_str!("../tests/golden/radiod/status-config-unreadable.json");

    /// `POST /apply`'s reply to a draft that sets `mounting = "uas"`: `mesh5` down (A4).
    pub const APPLY_UAS: &str = include_str!("../tests/golden/radiod/apply-uas.json");

    /// `POST /apply`'s reply to a `ground` draft with a negative antenna gain on `mesh24`: that band
    /// down (A6), `mesh5` runs (B16).
    pub const APPLY_NEGATIVE_GAIN: &str =
        include_str!("../tests/golden/radiod/apply-negative-gain.json");

    /// `POST /apply`'s reply to a draft that names a profile the image does not ship: both bands
    /// down, and the error.
    pub const APPLY_PROFILE_NOT_SHIPPED: &str =
        include_str!("../tests/golden/radiod/apply-profile-not-shipped.json");

    /// `POST /apply`'s reply to a draft with the node ID and the mesh name, sent before
    /// `PUT /passphrase`: both bands down, not provisioned, lacking only the passphrase.
    pub const APPLY_PASSPHRASE_MISSING: &str =
        include_str!("../tests/golden/radiod/apply-passphrase-missing.json");

    /// `GET /state` of a fresh node: no `node.toml`, so no revision, and its first plan, with
    /// nothing to do: both bands down, their units read inactive and no interface (ADR-196 item 5).
    pub const STATE_FRESH_NODE: &str = include_str!("../tests/golden/radiod/state-fresh-node.json");

    /// `GET /state` of a provisioned `ground` node's first plan: `mesh24`'s unit read running with
    /// no interface, so it is stopped first (ADR-196 item 4), and its radio reports another
    /// regdomain; `mesh5`'s unit read inactive; both cards at the default coverage class, so each
    /// band sets the node's (04 §4.2); each band's new interface, IPv6 turned off on it (ADR-180
    /// item 3, ADR-210). The revision stands for any: radiod's is skein-config's `Revision`, the
    /// SHA-256 of `node.toml`'s bytes in 64 lowercase hex digits, which a client only sends back.
    pub const STATE_PLAN: &str = include_str!("../tests/golden/radiod/state-plan.json");

    /// `GET /state` of the node of [`STATE_PLAN`] after that plan ran: IPv6 read off on each new
    /// interface, so the run's verification starts each band, its TX power first, at the next
    /// trigger (ADR-180 item 9, ADR-193).
    pub const STATE_UNCONVERGED: &str =
        include_str!("../tests/golden/radiod/state-unconverged.json");

    /// `GET /state` of the node of [`STATE_UNCONVERGED`] after the plan that started its bands ran:
    /// `mesh24` has joined with its `mesh_nolearn` read off, which it sets now (04 §4.2, ADR-210),
    /// and `mesh5`'s unit is read failed, so it starts again, its TX power first (ADR-196 item 5).
    pub const STATE_JOINED: &str = include_str!("../tests/golden/radiod/state-joined.json");
}
