// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The systems the testbed drives, one trait each (AGENTS.md: external systems behind ports): hwsim
//! and nl80211 for radios, the namespace files for network namespaces, rtnetlink for links.

use std::error::Error as StdError;
use std::fmt;
use std::future::Future;
use std::io;

use thiserror::Error;

use super::plan::{EudVeth, Netns, Radio};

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
