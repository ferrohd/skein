// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The testbed of a run on simhost (08 §2.1, ADR-090, ADR-093, ADR-096, ADR-098): wmediumd with the
//! run's stations and one medium per band, and for every node a network namespace holding two hwsim
//! radios, one per band, and, for a node with an EUD, the EUD's namespace and the veth between them;
//! in it, the node's container, which boots the `sim-node` system with the node's `node.toml` and
//! the run's passphrase.
//!
//! [`Plan::of`] derives every name and address from the run's node IDs, [`WmediumdConfig::of`] the
//! medium's configuration from the plan. [`up`] builds a plan with [`Ports`] (hwsim and nl80211 over
//! generic netlink, the namespace files, rtnetlink, wmediumd, NixOS's containers through systemd
//! over D-Bus, and hwsim's debugfs for radar), each of whose steps returns what it made, and
//! returns an [`Up`], which [`play`]s the run's links and events and which [`Up::down`] removes by
//! giving each back. [`session`] wraps it for `skein-sim run`: the plan prepared with the node
//! system and a new passphrase, one run per simhost, an earlier run's leftovers removed, the
//! testbed held for the scenario's duration.

mod air;
pub mod airtime;
mod batman;
mod containers;
mod csv;
mod events;
mod genl;
mod lifecycle;
mod links;
mod lock;
mod medium;
pub mod metrics;
mod netns;
mod node_system;
mod passphrase;
mod plan;
mod ports;
mod radar;
mod recorder;
pub mod session;
mod systemd;
pub mod traffic;
mod wmediumd;
mod wserver;

pub use air::{LinkUpdates, UPDATE_PERIOD};
pub use batman::{BatmanError, Neighbour, Route, Throughput};
pub use containers::{
    CONTAINER_CONFIG_DIR, CONTAINER_GCROOTS_DIR, CONTAINER_PROFILES_DIR, CONTAINER_STATE_DIR,
    ContainerPaths, NodeContainers, PreparedContainer,
};
pub use events::{EventLog, EventLogError, PlayError, Targets, play};
pub use genl::{Genl, NewRadio, ReplyError};
pub use lifecycle::{
    CleanFailed, Leftovers, Ports, Removal, RemovalFailed, SetupFailed, Step, TeardownFailed, Up,
    clean, up,
};
pub use links::Rtnl;
pub use lock::{LOCK_FILE, LockError, RunLock};
pub use medium::{StartedWmediumd, WMEDIUMD_CONFIG, WMEDIUMD_SOCKET, Wmediumd};
pub use netns::{NETNS_DIR, NetnsFd, NetnsFiles};
pub use node_system::{NODE_SYSTEM, NodeSystem, NodeSystemError};
pub use plan::{
    EUD_INTERFACE, EudVeth, IfName, LinkState, NODE_EUD_PORT, Netns, NodeBed, NodeContainer, Plan,
    Radio, VethEnd, eud_address,
};
pub use ports::{
    Air, Containers, Datagram, FileAction, Links, Listener, Medium, MediumAlarm, MediumLeftover,
    MediumWatch, Namespaces, NetlinkSocket, PortError, Radar, Radios, Sockets,
};
pub use radar::{DEBUGFS, HwsimDebugfs};
pub use recorder::{Recorder, Recording, Stop, ThreadFailure, Threaded, WorkError};
pub use systemd::{ActiveState, Job, JobResult, Systemd, SystemdError, Unit, Units};
pub use wmediumd::WmediumdConfig;
pub use wserver::{SnrUpdate, Wserver, WserverError};

#[cfg(test)]
mod fakes;
