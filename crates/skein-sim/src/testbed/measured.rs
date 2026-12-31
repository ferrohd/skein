// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run's directory says it measured (08 §2.6), read back for its asserts (ADR-127,
//! ADR-133, ADR-134) or a comparison's metrics (ADR-173): the files of the flows they measure,
//! those of `metrics/` that the other metrics read, and `events.csv`, which the report draws
//! (ADR-135); each read with the columns and records it was written with.

use std::collections::BTreeSet;
use std::time::Duration;

use skein_sim_model::records::{Measurements, MetricsFile};
use skein_sim_model::scenario::{Assert, MetricRef, Run};

use super::csv::ReadError;
use super::{airtime, events, metrics, traffic};
use crate::output::RunDir;

/// What `run`, whose directory is `dir`, measured that `asserts` and the report need, its
/// measurements ending at `end`: when the scenario's duration elapsed, or when the run was
/// stopped.
///
/// # Errors
/// [`ReadError`] if a file cannot be read, or is not what the run writes.
pub fn read(
    dir: &RunDir,
    run: &Run,
    asserts: &[Assert],
    end: Duration,
) -> Result<Measurements, ReadError> {
    read_for(dir, run, asserts.iter().map(Assert::metric), end)
}

/// What `run`, whose directory is `dir`, measured that `metrics` need, as [`read`] reads it for
/// asserts: those of its asserts and of comparisons (ADR-173), whose flows are the run's.
///
/// # Errors
/// [`ReadError`] if a file cannot be read, or is not what the run writes.
pub fn read_for<'m>(
    dir: &RunDir,
    run: &Run,
    metrics: impl IntoIterator<Item = MetricRef<'m>>,
    end: Duration,
) -> Result<Measurements, ReadError> {
    let mut measured = Measurements {
        end,
        ..Measurements::default()
    };
    let mut files = BTreeSet::new();
    for metric in metrics {
        files.extend(metric.reads());
        let Some(name) = metric.flow() else {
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
        // The scenario's check refuses an assert of a flow without a file, as the comparison
        // file's does a comparison's.
        if let Some(measure) = measure {
            let records = traffic::read(&dir.flows(), name, measure)?;
            measured.flows.insert(name.clone(), records);
        }
    }
    // Each file once, in `MetricsFile`'s order.
    for file in files {
        match file {
            MetricsFile::Channel => measured.channel = airtime::read_channel(&dir.metrics())?,
            MetricsFile::Airtime => measured.airtime = airtime::read_airtime(&dir.metrics())?,
            MetricsFile::Routes => measured.routes = metrics::read_routes(&dir.metrics())?,
            MetricsFile::Interfaces => {
                measured.interfaces = metrics::read_interfaces(&dir.metrics())?;
            }
            MetricsFile::Stations => measured.stations = metrics::read_stations(&dir.metrics())?,
        }
    }
    measured.events = events::read(&dir.events())?;
    Ok(measured)
}
