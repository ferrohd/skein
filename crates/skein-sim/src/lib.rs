// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Skein simulator (08 §2): scenario files and the runs they describe.
//!
//! A [`Scenario`](scenario::Scenario) is a parsed and validated scenario file (08 §2.4, ADR-091). It
//! expands into a [`Run`](scenario::Run) of N nodes, each with its trajectory, its [`mobility`]
//! track (ADR-103) and the `node.toml` the testbed writes for it (ADR-090). The [`testbed`] builds a
//! run on simhost: each node's network namespace with its radios and EUD link (ADR-093). [`link`]
//! gives what each node receives from each other on a band (ADR-101), with the run's seeded
//! [`random`] numbers.

pub mod link;
pub mod mobility;
pub mod output;
pub mod random;
pub mod scenario;
pub mod testbed;
