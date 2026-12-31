// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values and scenario texts for tests (feature `test-util`), as
//! `skein_common::testing` holds skein-common's: a value that is not one panics at the test's line
//! (`#[track_caller]`). A scenario's text is checked with [`Scenario::from_text`], and the image it
//! runs on is [`ImageConfig::reference`].
//!
//! [`Scenario::from_text`]: crate::scenario::Scenario::from_text
//! [`ImageConfig::reference`]: crate::scenario::ImageConfig::reference

use crate::scenario::{FlowName, NodeCount, Threshold};
use crate::units::Percent;

/// A run of `n` nodes.
///
/// # Panics
/// If `n` is no node count (`NodeCount::RANGE`), at the caller's line.
#[track_caller]
#[must_use]
pub const fn node_count(n: u8) -> NodeCount {
    match NodeCount::new(n) {
        Some(count) => count,
        None => panic!("NodeCount must be in NodeCount::RANGE"),
    }
}

/// The flow name `name`.
///
/// # Panics
/// If `name` is no flow name, at the caller's line.
#[track_caller]
#[must_use]
pub fn flow_name(name: &str) -> FlowName {
    match FlowName::try_from(name.to_owned()) {
        Ok(name) => name,
        Err(e) => panic!("{e}"),
    }
}

/// The threshold `text`, as an assert's `thresholds` writes it (`p(95) < 1.5`).
///
/// # Panics
/// If `text` is no threshold, at the caller's line.
#[track_caller]
#[must_use]
pub fn threshold(text: &str) -> Threshold {
    match text.parse() {
        Ok(threshold) => threshold,
        Err(e) => panic!("{e}"),
    }
}

/// A share of `pct` %.
///
/// # Panics
/// If `pct` is no share (negative, not finite), at the caller's line.
#[track_caller]
#[must_use]
pub fn percent(pct: f64) -> Percent {
    match Percent::try_from(pct) {
        Ok(share) => share,
        Err(e) => panic!("{e}"),
    }
}

/// A `[[nodes]]` table: node `n` standing at (`x`, 0) m, its antenna 1.5 m up. A table that needs
/// more appends its keys (`eud = { attached = true }`).
#[must_use]
pub fn static_node(n: u8, x: f64) -> String {
    format!(
        "[[nodes]]\nid = {n}\ntrajectory = {{ kind = \"static\", pos = [{x:?}, 0.0], height_m = 1.5 }}\n"
    )
}
