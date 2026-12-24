// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run's directory says it measured (08 §2.6), read back for its asserts (ADR-127,
//! ADR-133): the files of the flows they measure, `metrics/channel.csv` for the airtime's,
//! `metrics/originators.csv` for the routes', and `events.csv` for those that follow events, each
//! read with the columns and records it was written with.

use std::time::Duration;

use skein_sim_model::records::Measurements;
use skein_sim_model::scenario::{Assert, Metric, Run};

use super::csv::ReadError;
use super::{airtime, events, metrics, traffic};
use crate::output::RunDir;

/// What `run`, whose directory is `dir`, measured that `asserts` need, its measurements ending at
/// `end`: when the scenario's duration elapsed, or when the run was stopped.
///
/// # Errors
/// [`ReadError`] if a file cannot be read, or is not what the run writes.
pub fn read(
    dir: &RunDir,
    run: &Run,
    asserts: &[Assert],
    end: Duration,
) -> Result<Measurements, ReadError> {
    let mut measured = Measurements {
        end,
        ..Measurements::default()
    };
    let (mut channel, mut routes, mut events) = (false, false, false);
    for assert in asserts {
        match assert.metric() {
            Metric::Airtime { .. } => channel = true,
            Metric::Reroute { .. } => events = true,
            Metric::RouteSwitch { .. } => (routes, events) = (true, true),
            Metric::Formation { .. } | Metric::RouteChanges(_) | Metric::Looped { .. } => {
                routes = true;
            }
            Metric::Datagrams { .. } | Metric::Throughput(_) | Metric::Sessions { .. } => {}
        }
        let Some(name) = assert.metric().flow() else {
            continue;
        };
        if measured.flows.contains_key(name) {
            continue;
        }
        let measure = run
            .traffic()
            .iter()
            .find(|flow| flow.name() == name)
            .and_then(|flow| flow.traffic().measure());
        // The scenario's check refuses an assert of a flow without a file.
        if let Some(measure) = measure {
            let records = traffic::read(&dir.flows(), name, measure)?;
            measured.flows.insert(name.clone(), records);
        }
    }
    if channel {
        measured.channel = airtime::read_channel(&dir.metrics())?;
    }
    if routes {
        measured.routes = metrics::read_routes(&dir.metrics())?;
    }
    if events {
        measured.events = events::read(&dir.events())?;
    }
    Ok(measured)
}
