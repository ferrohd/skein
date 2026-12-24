// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Skein simulator (08 §2): scenario files and the runs they describe.
//!
//! A [`Scenario`](scenario::Scenario) is a parsed and validated scenario file (08 §2.4, ADR-091). It
//! expands into a [`Run`](scenario::Run) of N nodes, each with its trajectory, its [`mobility`]
//! track (ADR-103) and the `node.toml` the testbed writes for it (ADR-090). The [`testbed`] builds a
//! run on simhost: each node's network namespace with its radios and EUD link (ADR-093). [`link`]
//! gives what each node receives from each other on a band (ADR-101), with the run's seeded
//! random numbers.
//!
//! The modules are layers, each using only those of the layers before it:
//!
//! 1. [`ids`], the run's seed and the links between nodes; [`units`], the quantities.
//! 2. [`geo`], places on the map and in the local frame; `random`, `sim-rng-v1` (ADR-101);
//!    `propagation`, each band's propagation model.
//! 3. [`mobility`]: tracks, routes and random waypoint (ADR-103, ADR-104).
//! 4. [`scenario`]: scenario files and their runs.
//! 5. [`link`]: the link budget, and a run's links at a time with what its events do to them.
//! 6. [`output`]: a run's directory.
//! 7. [`testbed`]: a run on simhost.

pub mod geo;
pub mod ids;
pub mod link;
pub mod mobility;
pub mod output;
mod propagation;
mod random;
pub mod scenario;
pub mod testbed;
pub mod units;
