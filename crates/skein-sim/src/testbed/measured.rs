// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run's directory says it measured (08 §2.6), read back for its asserts (ADR-127,
//! ADR-133, ADR-134): the files of the flows they measure, and of `metrics/` and `events.csv`
//! those that the other metrics read, each read with the columns and records it was written with.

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
    let mut files = Files::default();
    for assert in asserts {
        files.add(assert.metric());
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
    if files.channel {
        measured.channel = airtime::read_channel(&dir.metrics())?;
    }
    if files.airtime {
        measured.airtime = airtime::read_airtime(&dir.metrics())?;
    }
    if files.routes {
        measured.routes = metrics::read_routes(&dir.metrics())?;
    }
    if files.interfaces {
        measured.interfaces = metrics::read_interfaces(&dir.metrics())?;
    }
    if files.stations {
        measured.stations = metrics::read_stations(&dir.metrics())?;
    }
    if files.events {
        measured.events = events::read(&dir.events())?;
    }
    Ok(measured)
}

/// The files besides the flows' that the asserts' metrics read.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per file of the run's directory, each read or not"
)]
struct Files {
    channel: bool,
    airtime: bool,
    routes: bool,
    interfaces: bool,
    stations: bool,
    events: bool,
}

impl Files {
    /// The files `metric` reads, added.
    const fn add(&mut self, metric: &Metric) {
        match metric {
            Metric::Datagrams { .. } | Metric::Throughput(_) | Metric::Sessions { .. } => {}
            Metric::Reroute { .. } => self.events = true,
            Metric::Airtime { .. } => self.channel = true,
            Metric::Formation { .. } | Metric::RouteChanges(_) | Metric::Looped { .. } => {
                self.routes = true;
            }
            Metric::RouteSwitch { .. } => (self.routes, self.events) = (true, true),
            Metric::OnChannel(_) | Metric::ChannelMhz { .. } => self.interfaces = true,
            Metric::Peers(_) => (self.interfaces, self.stations) = (true, true),
            Metric::ChannelMove { .. } => (self.interfaces, self.events) = (true, true),
            Metric::Frames(_) | Metric::CategoryAirtime(_) => {
                (self.channel, self.airtime) = (true, true);
            }
        }
    }
}
