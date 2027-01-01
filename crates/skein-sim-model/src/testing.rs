// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values and scenario texts for tests (feature `test-util`), as
//! `skein_common::testing` holds skein-common's: a value that is not one panics at the test's line
//! (`#[track_caller]`). A scenario's text is checked with [`Scenario::from_text`], and the image it
//! runs on is [`ImageConfig::reference`].
//!
//! [`Scenario::from_text`]: crate::scenario::Scenario::from_text
//! [`ImageConfig::reference`]: crate::scenario::ImageConfig::reference

use std::time::Duration;

use skein_common::radio::Band;

use crate::records::PlayedEvent;
use crate::scenario::{Acted, EventKind, FlowName, NodeCount, Played, Threshold};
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

/// The finite number `value`.
///
/// # Panics
/// If `value` is not finite, at the caller's line.
#[track_caller]
#[must_use]
pub fn finite(value: f64) -> crate::units::Finite {
    match crate::units::Finite::try_from(value) {
        Ok(finite) => finite,
        Err(e) => panic!("{e}"),
    }
}

/// A fraction of `value`, 0 to 1.
///
/// # Panics
/// If `value` is no fraction (below 0, above 1, not finite), at the caller's line.
#[track_caller]
#[must_use]
pub fn fraction(value: f64) -> crate::units::Fraction {
    match crate::units::Fraction::try_from(value) {
        Ok(fraction) => fraction,
        Err(e) => panic!("{e}"),
    }
}

/// Event `kind` played at `at` on `on`, a node or a link, and on `band` alone if its row names one:
/// as `events.csv`'s reader reads it ([`Played::read`]).
///
/// # Panics
/// If no row of `events.csv` says so, at the caller's line.
#[track_caller]
#[must_use]
pub fn played(at: Duration, kind: EventKind, on: Acted, band: Option<Band>) -> PlayedEvent {
    let (node, peer) = match on {
        Acted::Node(node) => (node, None),
        Acted::Link(link) => {
            let [a, b] = link.nodes();
            (a, Some(b))
        }
    };
    match Played::read(kind, node, peer, band) {
        Ok(played) => PlayedEvent { at, played },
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
