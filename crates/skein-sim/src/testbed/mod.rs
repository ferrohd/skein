// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The testbed of a run on simhost (08 §2.1, ADR-090, ADR-093): for every node, a network namespace
//! holding two hwsim radios, one per band, and, for a node with an EUD, the EUD's namespace and the
//! veth between them.
//!
//! [`Plan::of`] derives every name and address from the run's node IDs. [`up`] builds a plan with
//! [`Ports`] (hwsim and nl80211 over generic netlink, the namespace files, rtnetlink) and returns an
//! [`Up`], which [`Up::down`] removes. [`session::run`] wraps it for `skein-sim run`: one run per
//! simhost, an earlier run's leftovers removed, the testbed held for the scenario's duration.

mod genl;
mod lifecycle;
mod links;
mod lock;
mod netns;
mod plan;
mod ports;
pub mod session;

pub use genl::Genl;
pub use lifecycle::{
    CleanFailed, Ports, Removal, RemovalFailed, SetupFailed, Step, TeardownFailed, Up, clean, up,
};
pub use links::Rtnl;
pub use lock::{LOCK_FILE, LockError, RunLock};
pub use netns::{NETNS_DIR, NetnsFiles};
pub use plan::{EUD_INTERFACE, EudVeth, NODE_EUD_PORT, Netns, NodeBed, Plan, Radio, VethEnd};
pub use ports::{Links, Namespaces, PortError, Radios, Wiphy};

#[cfg(test)]
mod fakes;
