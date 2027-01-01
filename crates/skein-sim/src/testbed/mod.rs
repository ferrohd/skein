// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The testbed of a run on simhost (08 §2.1, ADR-090, ADR-093, ADR-096, ADR-098): wmediumd with the
//! run's stations and one medium per band, and for every node a network namespace holding two hwsim
//! radios, one per band, and, for a node with an EUD, the EUD's namespace and the veth between them;
//! in it, the node's container, which boots the `sim-node` system with the node's `node.toml` and
//! the run's passphrase.
//!
//! `Plan::of` derives every name and address from the run's node IDs, `WmediumdConfig::of` the
//! medium's configuration from the plan. `up` builds a plan with `Ports` (hwsim and nl80211 over
//! generic netlink, the namespace files, rtnetlink, wmediumd, NixOS's containers through systemd
//! over D-Bus, and hwsim's debugfs for radar), each of whose steps returns what it made, under the
//! run's lock, and returns an `Up`, which `Up::down` removes by giving each back, and the run's
//! `Script`, which `Up::hold_from` plays once: the run's links and events. [`session`] wraps it
//! for `skein-sim run`: the plan prepared with the node system and a new passphrase, one run per
//! simhost, an earlier run's leftovers removed, the testbed held for the scenario's duration.

use std::sync::{Mutex, MutexGuard, PoisonError};

mod air;
mod airtime;
mod announce;
mod clock;
mod containers;
mod csv;
mod events;
mod hwsim;
mod lifecycle;
mod links;
mod lock;
pub mod measured;
mod medium;
mod metrics;
mod netns;
mod node_system;
mod passphrase;
mod plan;
mod ports;
mod radar;
mod recorder;
pub mod session;
mod traffic;
mod units;
mod wire;
mod wmediumd;
mod wserver;

pub(crate) use skein_netlink as netlink; // shim: removed by S3.02d

pub use airtime::AirtimeError;
pub use airtime::phy::UnknownBasicRate;
pub use containers::ContainerPaths;
pub use csv::{CsvError, Fixed, FixedError, ReadError, RowProblem};
pub use events::{EventLogError, PlayError};
pub use lifecycle::{CleanFailed, Leftovers, Removal, RemovalFailed, SetupFailed, TeardownFailed};
pub use lock::LockError;
pub use metrics::{MetricsError, OpenError};
pub use netlink::{NetlinkError, NetlinkSocket, NoChannelMax};
pub use node_system::{NodeSystem, NodeSystemError};
pub use plan::{EudVeth, IfName, LinkState, Netns, NodeBed, NodeContainer, Plan, Radio, VethEnd};
pub use ports::{
    ContainerError, EnterError, FileAction, FileError, LinkError, MediumError, MediumLeftover,
    Misplaced, NetnsError, NotHeld, PortError, RadarError, RadioError, ThreadError,
};
pub use recorder::{RecorderError, ThreadFailure};
pub use traffic::{Endpoint, SocketError, TrafficError};
pub use units::Unit;
pub use wserver::WserverError;

/// Locks `m`, also when a panic poisoned it. What the testbed's mutexes guard changes in single
/// steps (a socket put in or taken out, a call recorded), which a panic does not cut in half, so it
/// is whole after one; and that panic is reported where it happened, which a second one here would
/// only bury.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod fakes;
