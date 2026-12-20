// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Building the testbed and removing it (ADR-090, ADR-093, ADR-096). [`up`] builds a [`Plan`] in
//! full or removes what it built; only it makes an [`Up`], which [`Up::down`] removes.
//!
//! The medium comes first: wmediumd runs before any radio exists, so every radio goes through it.
//! Removal destroys the radios first, wherever they are, then the namespaces with the interfaces in
//! them, then stops the medium. The radios cannot be removed one by one: hwsim deletes a radio only
//! from the namespace it is in (`hwsim_del_radio_nl`), so they are created to die with the port's
//! socket.

use std::fmt;

use skein_common::config::NodeId;
use skein_common::non_empty::NonEmpty;
use thiserror::Error;
use tracing::{debug, info, warn};

use super::plan::{Netns, NodeBed, Plan, Radio};
use super::ports::{Links, Medium, MediumWatch, Namespaces, PortError, Radios};
use super::wmediumd::WmediumdConfig;

/// The systems the testbed drives.
#[derive(Debug)]
pub struct Ports<R, N, L, M> {
    /// hwsim radios.
    pub radios: R,
    /// Network namespaces.
    pub namespaces: N,
    /// Network interfaces.
    pub links: L,
    /// The medium: wmediumd.
    pub medium: M,
}

/// A testbed that is up: the medium runs, and every node's namespaces, radios and EUD link exist.
#[derive(Debug)]
#[must_use = "the testbed stays up until `down` removes it"]
pub struct Up<R, N, L, M> {
    ports: Ports<R, N, L, M>,
    /// The namespaces made, in order.
    namespaces: Vec<Netns>,
    /// Completes if the medium stops.
    medium: MediumWatch,
}

/// Builds `plan`: the medium with the plan's [`WmediumdConfig`], then for each node, in ID order,
/// its namespaces, then its radios, moved into its namespace, then its EUD link.
///
/// # Errors
/// [`SetupFailed`] at the first step that fails, after removing everything built before it.
pub async fn up<R, N, L, M>(
    plan: &Plan,
    mut ports: Ports<R, N, L, M>,
) -> Result<Up<R, N, L, M>, SetupFailed>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
    M: Medium + Send,
{
    let medium = match ports.medium.start(&WmediumdConfig::of(plan)).await {
        Ok(watch) => watch,
        Err(source) => {
            // A start that failed half way is undone too.
            let rollback = remove(ports, Vec::new()).await;
            return Err(SetupFailed {
                step: Step::StartMedium,
                source,
                rollback,
            });
        }
    };
    let mut namespaces = Vec::new();
    for node in plan.nodes() {
        if let Err((step, source)) = build_node(*node, &mut ports, &mut namespaces).await {
            let rollback = remove(ports, namespaces).await;
            return Err(SetupFailed {
                step,
                source,
                rollback,
            });
        }
        debug!(node = %node.id(), "node built");
    }
    info!(nodes = plan.nodes().len(), "testbed up");
    Ok(Up {
        ports,
        namespaces,
        medium,
    })
}

/// Builds one node, recording each namespace it makes in `namespaces`.
async fn build_node<R, N, L, M>(
    node: NodeBed,
    ports: &mut Ports<R, N, L, M>,
    namespaces: &mut Vec<Netns>,
) -> Result<(), (Step, PortError)>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
{
    for netns in node.namespaces() {
        ports
            .namespaces
            .add(netns)
            .await
            .map_err(|e| (Step::AddNamespace(netns), e))?;
        namespaces.push(netns);
    }
    for radio in node.radios() {
        let wiphy = ports
            .radios
            .create(radio)
            .await
            .map_err(|e| (Step::CreateRadio(radio), e))?;
        ports
            .radios
            .move_to(radio, wiphy, node.netns())
            .await
            .map_err(|e| (Step::MoveRadio(radio), e))?;
    }
    if let Some(link) = node.eud_link() {
        ports
            .links
            .add_eud_link(link)
            .await
            .map_err(|e| (Step::AddEudLink(node.id()), e))?;
    }
    Ok(())
}

impl<R, N, L, M> Up<R, N, L, M>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
    M: Medium + Send,
{
    /// What completes if the medium stops while the testbed is up.
    pub const fn medium_watch(&mut self) -> &mut MediumWatch {
        &mut self.medium
    }

    /// Removes the testbed: the radios, then the namespaces in the reverse of their order, then the
    /// medium. A step that fails does not stop the others.
    ///
    /// # Errors
    /// [`TeardownFailed`] with every step that failed.
    pub async fn down(self) -> Result<(), TeardownFailed> {
        let report = remove(self.ports, self.namespaces).await;
        match NonEmpty::try_from_vec(report).ok() {
            None => {
                info!("testbed down");
                Ok(())
            }
            Some(failures) => Err(TeardownFailed(failures)),
        }
    }
}

/// Removes the radios, then `namespaces` in reverse, then the medium; returns the steps that
/// failed.
async fn remove<R, N, L, M>(ports: Ports<R, N, L, M>, namespaces: Vec<Netns>) -> Vec<RemovalFailed>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
    M: Medium + Send,
{
    let Ports {
        radios,
        namespaces: mut port,
        links: _,
        mut medium,
    } = ports;
    let mut failures = Vec::new();
    if let Err(source) = radios.destroy_all().await {
        failures.push(RemovalFailed {
            step: Removal::Radios,
            source,
        });
    }
    for netns in namespaces.into_iter().rev() {
        if let Err(source) = port.delete(netns).await {
            failures.push(RemovalFailed {
                step: Removal::Namespace(netns),
                source,
            });
        }
    }
    if let Err(source) = medium.stop().await {
        failures.push(RemovalFailed {
            step: Removal::Medium,
            source,
        });
    }
    failures
}

/// What an earlier run left and [`clean`] removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftovers {
    /// Its namespaces.
    pub namespaces: Vec<Netns>,
    /// Whether its medium ran, or its configuration was there.
    pub medium: bool,
}

/// Removes what an earlier run left: a run that was killed cannot remove its namespaces or stop its
/// medium. Its radios died with it.
///
/// # Errors
/// [`CleanFailed`] if the namespaces cannot be listed, or with every leftover that could not be
/// removed.
pub async fn clean<N, M>(namespaces: &mut N, medium: &mut M) -> Result<Leftovers, CleanFailed>
where
    N: Namespaces + Send,
    M: Medium + Send,
{
    let leftovers = namespaces.list().await.map_err(CleanFailed::List)?;
    let mut failures = Vec::new();
    for &netns in &leftovers {
        warn!(%netns, "removing a namespace an earlier run left");
        if let Err(source) = namespaces.delete(netns).await {
            failures.push(RemovalFailed {
                step: Removal::Namespace(netns),
                source,
            });
        }
    }
    let medium = medium.clean().await.unwrap_or_else(|source| {
        failures.push(RemovalFailed {
            step: Removal::Medium,
            source,
        });
        true
    });
    match NonEmpty::try_from_vec(failures).ok() {
        None => Ok(Leftovers {
            namespaces: leftovers,
            medium,
        }),
        Some(failures) => Err(CleanFailed::Remove(failures)),
    }
}

/// A step of building the testbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Starting the medium.
    StartMedium,
    /// Creating a namespace.
    AddNamespace(Netns),
    /// Creating a radio.
    CreateRadio(Radio),
    /// Moving a radio into its node's namespace.
    MoveRadio(Radio),
    /// Creating a node's EUD link.
    AddEudLink(NodeId),
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StartMedium => f.write_str("starting the medium (wmediumd)"),
            Self::AddNamespace(netns) => write!(f, "creating network namespace {netns}"),
            Self::CreateRadio(radio) => write!(f, "creating radio {radio}"),
            Self::MoveRadio(radio) => {
                write!(f, "moving radio {radio} into {}", Netns::Node(radio.node()))
            }
            Self::AddEudLink(node) => write!(f, "creating the EUD link of node {node}"),
        }
    }
}

/// A step of removing the testbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Destroying the radios.
    Radios,
    /// Removing a namespace.
    Namespace(Netns),
    /// Stopping the medium.
    Medium,
}

impl fmt::Display for Removal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Radios => f.write_str("destroying the radios"),
            Self::Namespace(netns) => write!(f, "removing network namespace {netns}"),
            Self::Medium => f.write_str("stopping the medium (wmediumd)"),
        }
    }
}

/// A removal step that failed.
#[derive(Debug, Error)]
#[error("{step}")]
pub struct RemovalFailed {
    /// The step.
    pub step: Removal,
    /// Why.
    #[source]
    pub source: PortError,
}

/// Building the testbed failed; what was built before is removed.
#[derive(Debug, Error)]
#[error("{step}")]
pub struct SetupFailed {
    /// The step that failed.
    pub step: Step,
    /// Why.
    #[source]
    pub source: PortError,
    /// The removal steps that failed while undoing the steps before; none if all went.
    pub rollback: Vec<RemovalFailed>,
}

/// Removing the testbed failed in some steps; the others were done.
#[derive(Debug, Error)]
#[error("{} step(s) of removing the testbed failed", .0.len())]
pub struct TeardownFailed(pub NonEmpty<RemovalFailed>);

/// The leftovers of an earlier run could not all be removed.
#[derive(Debug, Error)]
pub enum CleanFailed {
    /// The namespaces could not be listed.
    #[error("listing network namespaces")]
    List(#[source] PortError),
    /// Some could not be removed.
    #[error("{} leftover(s) could not be removed", .0.len())]
    Remove(NonEmpty<RemovalFailed>),
}

impl SetupFailed {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self.step {
            Step::StartMedium => "start-medium",
            Step::AddNamespace(_) => "add-namespace",
            Step::CreateRadio(_) => "create-radio",
            Step::MoveRadio(_) => "move-radio",
            Step::AddEudLink(_) => "add-eud-link",
        }
    }
}

#[cfg(test)]
mod tests;
