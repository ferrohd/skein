// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Skein simulator (08 §2): the runs of scenario files on simhost.
//!
//! The model is [`skein_sim_model`] (ADR-114): scenario files, the
//! [`Run`](skein_sim_model::scenario::Run) each expands into and the links between its nodes. The
//! [`testbed`] builds a run on simhost: each node's network namespace with its radios and EUD link
//! (ADR-093), then the links the model gives (ADR-105), the events (ADR-107) and the traffic
//! (ADR-110). [`output`] is the run's directory (ADR-110), with its report (ADR-127, ADR-135).
//!
//! The modules are layers, each using only those of the layers before it:
//!
//! 1. `fs`: the file helpers, and blocking work off the runtime's threads.
//! 2. [`provenance`]: what a run ran on.
//! 3. [`output`]: a run's directory.
//! 4. [`testbed`]: a run on simhost.

use std::error::Error;

mod fs;
pub mod output;
pub mod provenance;
pub mod testbed;

/// `error` as `tracing` takes an error for a field: a `dyn Error`, which it records with its sources
/// (`error.sources=[…]`); a concrete error type is no field value.
#[must_use]
pub fn as_dyn_error<E: Error + 'static>(error: &E) -> &(dyn Error + 'static) {
    error
}
