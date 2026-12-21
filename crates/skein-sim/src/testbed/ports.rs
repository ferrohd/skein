// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The systems the testbed drives, one trait each (AGENTS.md: external systems behind ports): hwsim
//! and nl80211 for radios, the namespace files for network namespaces, rtnetlink for links,
//! wmediumd for the medium, and NixOS's containers for the nodes.

use std::error::Error as StdError;
use std::fmt;
use std::future::Future;
use std::io;

use skein_common::config::NodeId;
use thiserror::Error;
use tokio::sync::oneshot;

use super::plan::{EudVeth, Netns, NodeContainer, Radio};
use super::systemd::SystemdError;
use super::wmediumd::WmediumdConfig;

/// A radio's wiphy index, which nl80211 names it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Wiphy(pub u32);

impl fmt::Display for Wiphy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "wiphy {}", self.0)
    }
}

/// hwsim radios (generic netlink: `MAC80211_HWSIM`, `nl80211`).
pub trait Radios {
    /// Creates `radio` in simhost's namespace, where wmediumd runs (ADR-090), and returns its
    /// wiphy index.
    fn create(&mut self, radio: Radio) -> impl Future<Output = Result<Wiphy, PortError>> + Send;

    /// Moves a radio into a namespace.
    fn move_to(
        &mut self,
        radio: Radio,
        wiphy: Wiphy,
        netns: Netns,
    ) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Destroys every radio this port created, wherever it is.
    fn destroy_all(self) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// Named network namespaces.
pub trait Namespaces {
    /// Creates a namespace.
    fn add(&mut self, netns: Netns) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Removes a namespace; the interfaces in it go with it.
    fn delete(&mut self, netns: Netns) -> impl Future<Output = Result<(), PortError>> + Send;

    /// The namespaces of skein-sim's names that exist.
    fn list(&mut self) -> impl Future<Output = Result<Vec<Netns>, PortError>> + Send;
}

/// Network interfaces (rtnetlink).
pub trait Links {
    /// Creates a node's EUD link: a veth pair, each end in its namespace.
    fn add_eud_link(&mut self, link: EudVeth)
    -> impl Future<Output = Result<(), PortError>> + Send;
}

/// The medium between the radios: wmediumd (08 §2.3).
pub trait Medium {
    /// Starts the medium with `config`. The watch completes if the medium stops before
    /// [`Self::stop`] stops it.
    fn start(
        &mut self,
        config: &WmediumdConfig,
    ) -> impl Future<Output = Result<MediumWatch, PortError>> + Send;

    /// Stops the medium and removes its configuration; a medium that does not run is left as it is.
    fn stop(&mut self) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Stops a medium an earlier run left running and removes its configuration; returns whether
    /// there was anything to remove.
    fn clean(&mut self) -> impl Future<Output = Result<bool, PortError>> + Send;
}

/// The nodes' containers (ADR-098). Its methods take `&self`, so the testbed starts and stops every
/// container at once.
pub trait Containers {
    /// Writes the container's files, starts it, and waits until it has booted.
    fn start(
        &self,
        container: NodeContainer<'_>,
    ) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Stops the node's container, waits until it has stopped, then removes its files. A container
    /// that does not run, and files that do not exist, are left as they are.
    fn remove(&self, node: NodeId) -> impl Future<Output = Result<(), PortError>> + Send;

    /// The nodes whose containers' files exist: what an earlier run left.
    fn list(&self) -> impl Future<Output = Result<Vec<NodeId>, PortError>> + Send;
}

/// Completes when the medium stops: [`MediumWatch::stopped`]. The other end, a [`MediumAlarm`],
/// tells it; so does dropping the alarm. Once it has, it stays stopped.
#[derive(Debug)]
#[must_use = "the watch is how a run learns that its medium stopped"]
pub struct MediumWatch(Option<oneshot::Receiver<()>>);

/// Tells a [`MediumWatch`] that its medium stopped.
#[derive(Debug)]
pub struct MediumAlarm(oneshot::Sender<()>);

impl MediumWatch {
    /// A watch and its alarm.
    pub fn new() -> (MediumAlarm, Self) {
        let (alarm, watch) = oneshot::channel();
        (MediumAlarm(alarm), Self(Some(watch)))
    }

    /// Waits until the medium stops; once it has, returns at once.
    pub async fn stopped(&mut self) {
        if let Some(alarm) = &mut self.0 {
            // A dropped alarm means the same: nothing watches the medium any more.
            let _ = alarm.await;
            // tokio's receiver panics if awaited again once it completed.
            self.0 = None;
        }
    }
}

impl MediumAlarm {
    /// The medium stopped.
    pub fn ring(self) {
        // A watch that is gone has nobody to tell.
        let _ = self.0.send(());
    }
}

/// Why a port could not do what it was asked.
#[derive(Debug, Error)]
pub enum PortError {
    /// The kernel refused the request.
    #[error("the kernel refused it")]
    Refused(#[source] io::Error),
    /// A file of the kernel's or of the namespaces could not be used.
    #[error("{what}")]
    Io {
        /// What was being done.
        what: String,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
    /// The netlink exchange failed: the socket, or a reply that is not one.
    #[error("netlink")]
    Netlink(#[source] Box<dyn StdError + Send + Sync>),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[source] tokio::task::JoinError),
    /// The kernel acknowledged nothing.
    #[error("the kernel did not reply")]
    NoReply,
    /// The radio's name is taken, and the kernel gave the new radio a name of its own (cfg80211
    /// does so without an error).
    #[error("the name {0} is taken")]
    NameTaken(Radio),
    /// systemd did not do what it was asked.
    #[error("systemd")]
    Systemd(#[from] SystemdError),
    /// A unit that should be stopped runs: something other than skein-sim started it.
    #[error("{0} is already running")]
    AlreadyRunning(&'static str),
}

impl PortError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Refused(_) => "refused",
            Self::Io { .. } => "io",
            Self::Netlink(_) => "netlink",
            Self::Task(_) => "task",
            Self::NoReply => "no-reply",
            Self::NameTaken(_) => "name-taken",
            Self::Systemd(e) => e.kind(),
            Self::AlreadyRunning(_) => "already-running",
        }
    }

    /// The error of doing `what` with a file.
    pub(super) fn io(what: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            what: what.into(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_medium_that_stopped_stays_stopped_however_often_it_is_asked() {
        let ring: fn(MediumAlarm) = MediumAlarm::ring;
        for (how, end) in [("rung", ring), ("dropped", drop)] {
            let (alarm, mut watch) = MediumWatch::new();
            end(alarm);
            for _ in 0..3 {
                watch.stopped().await;
            }
            assert!(watch.0.is_none(), "{how}: the alarm is let go");
        }
    }
}
