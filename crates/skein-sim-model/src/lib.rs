// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Skein simulator's model (08 §2, ADR-114): scenario files, the runs they describe, how the
//! nodes move and the links between them.
//!
//! A [`Scenario`](scenario::Scenario) is a parsed and validated scenario file (08 §2.4, ADR-091). It
//! expands into a [`Run`](scenario::Run) of N nodes, each with its trajectory, its [`mobility`]
//! track (ADR-103) and the `node.toml` the testbed writes for it (ADR-090). [`link`] gives what
//! each node receives from each other on a band (ADR-101), with the run's seeded random numbers.
//! `skein-sim` builds a run on simhost and writes its directory.
//!
//! Pure and synchronous, as `skein-common` (ADR-075): no async runtime, netlink, D-Bus, namespaces
//! or run output, and only the dependencies listed in `nix/rust.nix` (`checks.crate-deps`).
//!
//! The modules are layers, each using only those of the layers before it:
//!
//! 1. [`ids`], the run's seed and the links between nodes; [`units`], the quantities; `airtime`,
//!    what a frame's airtime counts as, which [`records`] re-exports.
//! 2. `geo`, places on the map and in the local frame; `random`, `sim-rng-v1` (ADR-101);
//!    `propagation`, each band's propagation model.
//! 3. [`mobility`]: tracks, routes and random waypoint (ADR-103, ADR-104).
//! 4. [`scenario`]: scenario files and their runs.
//! 5. [`link`]: the link budget, and a run's links at a time with what its events do to them.
//! 6. [`records`]: what a run measured, as its directory's files say it.
//! 7. [`verdict`]: a run's asserts judged by what it measured (ADR-127).
//! 8. [`comparison`]: comparison files, and runs of their variants compared (ADR-173).
//! 9. [`plot`]: what each assert's plot in the run's report draws (ADR-135).
//! 10. [`check`]: what `skein-sim check` prints of a run.
//!
//! Other crates' tests take the example scenarios from `examples` and build this crate's values with
//! `testing` (feature `test-util`).

// A check returns its value or every problem it found (`Result<T, NonEmpty<P>>`, combined with
// `non_empty::both`), so no arm is unreachable by an invariant only a comment states (S3.02s). On
// here, not in `[workspace.lints]`: other crates' tests still write `unreachable!`, and Cargo takes
// no lint of a crate's own beside `[lints] workspace = true`.
#![warn(clippy::unreachable)]

mod airtime;
pub mod check;
pub mod comparison;
#[cfg(any(test, feature = "test-util"))]
pub mod examples;
mod geo;
pub mod ids;
pub mod link;
pub mod mobility;
pub mod plot;
mod propagation;
mod random;
pub mod records;
pub mod scenario;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
pub mod units;
pub mod verdict;
