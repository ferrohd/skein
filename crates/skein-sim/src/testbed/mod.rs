// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The testbed of a run on simhost (08 §2.1, ADR-090, ADR-093, ADR-096): wmediumd with the run's
//! stations and one medium per band, and for every node a network namespace holding two hwsim
//! radios, one per band, and, for a node with an EUD, the EUD's namespace and the veth between them.
//!
//! [`Plan::of`] derives every name and address from the run's node IDs, [`WmediumdConfig::of`] the
//! medium's configuration from the plan. [`up`] builds a plan with [`Ports`] (hwsim and nl80211 over
//! generic netlink, the namespace files, rtnetlink, wmediumd through systemd over D-Bus) and returns
//! an [`Up`], which [`Up::down`] removes. [`session::run`] wraps it for `skein-sim run`: one run per
//! simhost, an earlier run's leftovers removed, the testbed held for the scenario's duration.

mod genl;
mod lifecycle;
mod links;
mod lock;
mod medium;
mod netns;
mod plan;
mod ports;
pub mod session;
mod systemd;
mod wmediumd;

pub use genl::Genl;
pub use lifecycle::{
    CleanFailed, Leftovers, Ports, Removal, RemovalFailed, SetupFailed, Step, TeardownFailed, Up,
    clean, up,
};
pub use links::Rtnl;
pub use lock::{LOCK_FILE, LockError, RunLock};
pub use medium::{WMEDIUMD_CONFIG, WMEDIUMD_SOCKET, WMEDIUMD_UNIT, Wmediumd};
pub use netns::{NETNS_DIR, NetnsFiles};
pub use plan::{EUD_INTERFACE, EudVeth, NODE_EUD_PORT, Netns, NodeBed, Plan, Radio, VethEnd};
pub use ports::{Links, Medium, MediumAlarm, MediumWatch, Namespaces, PortError, Radios, Wiphy};
pub use systemd::{ActiveState, Job, Systemd, SystemdError};
pub use wmediumd::WmediumdConfig;

#[cfg(test)]
mod fakes;
