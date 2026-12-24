// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Building the testbed and removing it (ADR-090, ADR-093, ADR-096, ADR-098). [`up`] builds a
//! [`Plan`] in full or removes what it built, under the run's lock (ADR-093 item 5), which the
//! testbed borrows while it is up; only it makes an [`Up`], which [`Up::down`] removes, and the
//! run's [`Script`], which [`Up::hold_from`] takes to play the run's links and events, so the run
//! is played once. [`clean`] too takes the lock.
//!
//! The medium comes first: wmediumd runs before any radio exists, so every radio goes through it.
//! Each radio's `card_max` is read when it is created, before it leaves simhost's namespace, and
//! every link's SNR is set once every radio exists (ADR-105). The containers come last, once every
//! node's radios and EUD link are in its namespace, as a node's hardware is there before it boots:
//! every container's files first, then every boot at once. Removal stops the containers first,
//! then destroys the radios, wherever they are, then the namespaces with the interfaces in them,
//! then stops the medium. hwsim deletes a radio by name only from the namespace it is in
//! (`hwsim_del_radio_nl`), so radios are created to die with a socket of their node's (ADR-108):
//! closing them all destroys every radio, and a power-off closes its node's alone.
//!
//! Each port operation is all or nothing and returns what it made (ports.rs); a setup keeps those
//! in its ledger, and its removal gives each back to the operation that undoes it. So a removal
//! undoes exactly what was done: a medium that refused to start is not stopped, and a container
//! whose files were never written is not removed.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::time::Duration;

use futures::future::{join_all, try_join_all};
use skein_common::identity::NodeId;
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::Khz;
use skein_common::tx_power::TxLevel;
use skein_sim_model::link::CardMax;
use skein_sim_model::scenario::Timeline;
use thiserror::Error;
use tokio::time::Instant;
use tracing::{debug, error, info, warn};

use super::air::LinkUpdates;
use super::events::{EventLog, PlayError, Targets, play};
use super::lock::RunLock;
use super::netns::{NetnsFd, PlacedVeth};
use super::plan::{EudVeth, Netns, NodeBed, Plan, Radio};
use super::ports::{
    Air as _, Containers, Links, Medium, MediumLeftover, MediumWatch, Namespaces, PortError, Radar,
    Radios,
};
use super::wmediumd::WmediumdConfig;

/// The systems the testbed drives.
#[derive(Debug)]
pub(crate) struct Ports<R, N, L, M, C, D> {
    /// hwsim radios.
    pub(crate) radios: R,
    /// Network namespaces.
    pub(crate) namespaces: N,
    /// Network interfaces.
    pub(crate) links: L,
    /// The medium: wmediumd.
    pub(crate) medium: M,
    /// The nodes' containers.
    pub(crate) containers: C,
    /// The radios' radar.
    pub(crate) radar: D,
}

/// A testbed that is up: the medium runs with every link set, every node's namespaces, radios and
/// EUD link exist, and every node's container has booted. It borrows the run's lock, which stays
/// taken until the testbed is gone. Dropped without [`Up::down`], it logs an error: what it built
/// stays until `skein-sim clean` removes it.
#[derive(Debug)]
#[must_use = "the testbed stays up until `down` removes it"]
pub(crate) struct Up<'l, R, N, L, M: Medium, C: Containers, D> {
    /// Held, not read: one run per simhost (ADR-093 item 5).
    _lock: &'l RunLock,
    ports: Ports<R, N, L, M, C, D>,
    built: Built<M::Started, C::Prepared>,
    /// Completes if the medium stops.
    medium: MediumWatch,
    /// The nodes, which a power-on builds again.
    nodes: Vec<NodeBed>,
    not_down: NotDown,
}

/// What a hold plays (ADR-105, ADR-107): the links as set at t = 0, which follow the nodes from
/// then on, and the run's events. Only [`up`] makes one, and [`Up::hold_from`] takes it: a second
/// hold, which would play every event again from a new t = 0, has none to take (E0382, so it must
/// never be `Clone`).
#[derive(Debug)]
pub(crate) struct Script {
    links: LinkUpdates,
    events: Timeline,
}

/// What a setup built after its medium started, in order: what each step returned, which its undo
/// takes back. The radios are the radios port's own, which destroys them all.
#[derive(Debug)]
struct Built<S, P> {
    medium: S,
    namespaces: Vec<NetnsFd>,
    containers: Vec<(NodeId, P)>,
}

/// Logs an error when dropped: part of an [`Up`], which only [`Up::down`] lets go of it quietly.
#[derive(Debug)]
struct NotDown;

impl Drop for NotDown {
    fn drop(&mut self) {
        error!("the testbed was dropped without being removed; `skein-sim clean` removes it");
    }
}

/// Builds `plan` under the run's `lock`: the medium with the plan's [`WmediumdConfig`], then for
/// each node, in ID order, its namespaces, then its radios, each with its `card_max` read and moved
/// into its namespace, then its EUD link; then every link's SNR at t = 0 (ADR-105); then every
/// node's container's files, then every container's boot at once. Returns the testbed, and the
/// script its hold plays.
///
/// # Errors
/// [`SetupFailed`] at the first step that fails, after removing everything built before it. All
/// containers' files are written, even after one fails; of the boots, the first that fails ends
/// the wait for the others.
///
/// # Cancel safety
/// Not cancel-safe: a setup dropped half way leaves what it built (but the radios, which go with
/// the radios port's sockets) until `skein-sim clean` removes it. `skein-sim run` never drops one.
pub(crate) async fn up<'l, R, N, L, M, C, D>(
    lock: &'l RunLock,
    plan: &Plan,
    mut ports: Ports<R, N, L, M, C, D>,
) -> Result<(Up<'l, R, N, L, M, C, D>, Script), SetupFailed>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
    M: Medium + Send,
    C: Containers + Sync,
    D: Radar + Send,
{
    let (started, watch) = match ports.medium.start(&WmediumdConfig::of(plan)).await {
        Ok(started) => started,
        // A start is all or nothing: there is nothing to undo.
        Err(source) => {
            return Err(SetupFailed {
                step: Step::StartMedium,
                source,
                rollback: Vec::new(),
            });
        }
    };
    let mut built = Built {
        medium: started,
        namespaces: Vec::new(),
        containers: Vec::new(),
    };
    let channels: BTreeMap<Radio, Khz> = plan
        .links()
        .channels()
        .map(|(node, band, frequency)| (Radio::new(node, band), frequency))
        .collect();
    let mut cards = BTreeMap::new();
    for node in plan.nodes() {
        let mut radios = RadioCards {
            channels: &channels,
            cards: &mut cards,
        };
        if let Err((step, source)) =
            build_node(node, &mut ports, &mut built.namespaces, &mut radios).await
        {
            return Err(SetupFailed {
                step,
                source,
                rollback: remove(ports, built).await,
            });
        }
        debug!(node = %node.id(), "node built");
    }
    let mut links = LinkUpdates::new(plan.links().clone().with_cards(|node, band| {
        cards
            .get(&Radio::new(node, band))
            .map_or(CardMax::Unknown, |&level| CardMax::Reported(level))
    }));
    let initial = links.changes_at(Duration::ZERO);
    if let Err(source) = built.medium.set(&initial).await {
        return Err(SetupFailed {
            step: Step::SetLinks,
            source,
            rollback: remove(ports, built).await,
        });
    }
    info!(links = initial.len(), "links set");
    if let Err((step, source)) =
        prepare_and_boot(plan, &ports.containers, &mut built.containers).await
    {
        return Err(SetupFailed {
            step,
            source,
            rollback: remove(ports, built).await,
        });
    }
    info!(nodes = plan.nodes().len(), "testbed up");
    let up = Up {
        _lock: lock,
        ports,
        built,
        medium: watch,
        nodes: plan.nodes().to_vec(),
        not_down: NotDown,
    };
    let script = Script {
        links,
        events: plan.events().clone(),
    };
    Ok((up, script))
}

/// The radios whose `card_max` is read, with the frequency of each, and the levels read so far.
struct RadioCards<'a> {
    channels: &'a BTreeMap<Radio, Khz>,
    cards: &'a mut BTreeMap<Radio, TxLevel>,
}

/// Builds one node, recording each namespace it makes in `namespaces`, the node's own first, and
/// each `card_max` it reads in `radios`.
async fn build_node<R, N, L, M, C, D>(
    node: &NodeBed,
    ports: &mut Ports<R, N, L, M, C, D>,
    namespaces: &mut Vec<NetnsFd>,
    radios: &mut RadioCards<'_>,
) -> Result<(), (Step, PortError)>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
{
    let own = add_namespace(&mut ports.namespaces, node.netns()).await?;
    let eud = match node.eud_link() {
        None => None,
        Some(link) => match add_namespace(&mut ports.namespaces, link.eud_end().netns()).await {
            Ok(netns) => Some((link, netns)),
            Err(failed) => {
                namespaces.push(own);
                return Err(failed);
            }
        },
    };
    let filled = fill_node(node, ports, &own, eud.as_ref(), radios).await;
    namespaces.push(own);
    namespaces.extend(eud.map(|(_, netns)| netns));
    filled
}

/// Makes the namespace `netns`.
async fn add_namespace<N: Namespaces + Send>(
    port: &mut N,
    netns: Netns,
) -> Result<NetnsFd, (Step, PortError)> {
    port.add(netns)
        .await
        .map_err(|e| (Step::AddNamespace(netns), e))
}

/// Gives a node whose namespaces exist its radios, moved into `own` once the `card_max` of those
/// in `radios` is read, and its EUD link to `eud`.
async fn fill_node<R, N, L, M, C, D>(
    node: &NodeBed,
    ports: &mut Ports<R, N, L, M, C, D>,
    own: &NetnsFd,
    eud: Option<&(EudVeth, NetnsFd)>,
    radios: &mut RadioCards<'_>,
) -> Result<(), (Step, PortError)>
where
    R: Radios + Send,
    L: Links + Send,
{
    for radio in node.radios() {
        let created = ports
            .radios
            .create(radio)
            .await
            .map_err(|e| (Step::CreateRadio(radio), e))?;
        // A band that is down has no channel, and its radio no link.
        if let Some(&frequency) = radios.channels.get(&radio) {
            let level = ports
                .radios
                .card_max(&created, frequency)
                .await
                .map_err(|e| (Step::ReadCardMax(radio), e))?;
            info!(%radio, mhz = %frequency, card_max = %level, "card_max");
            radios.cards.insert(radio, level);
        }
        let moving = |e: PortError| (Step::MoveRadio(radio), e);
        let placed = own.place(created).map_err(|e| moving(e.into()))?;
        ports.radios.move_to(placed).await.map_err(moving)?;
    }
    if let Some((link, netns)) = eud {
        let adding = |e: PortError| (Step::AddEudLink(node.id()), e);
        let placed = PlacedVeth::new(*link, own, netns).map_err(|e| adding(e.into()))?;
        ports.links.add_eud_link(placed).await.map_err(adding)?;
    }
    Ok(())
}

/// Writes every node's container's files, each in full or not at all and none given up half way,
/// recording each prepared container in `prepared`; then boots them all at once. A boot that is
/// given up when another fails is undone with the prepared container.
async fn prepare_and_boot<C: Containers + Sync>(
    plan: &Plan,
    port: &C,
    prepared: &mut Vec<(NodeId, C::Prepared)>,
) -> Result<(), (Step, PortError)> {
    let preparing = plan.containers().map(|container| async move {
        let node = container.node();
        (node, port.prepare(container).await)
    });
    let mut failed = None;
    for (node, result) in join_all(preparing).await {
        match result {
            Ok(container) => prepared.push((node, container)),
            Err(source) if failed.is_none() => {
                failed = Some((Step::PrepareContainer(node), source));
            }
            Err(source) => {
                let source: &(dyn std::error::Error + 'static) = &source;
                warn!(%node, error = source, "preparing a container failed too");
            }
        }
    }
    if let Some(failed) = failed {
        return Err(failed);
    }
    let boots = prepared.iter().map(|(node, container)| async move {
        port.boot(container)
            .await
            .map_err(|e| (Step::BootContainer(*node), e))
    });
    try_join_all(boots).await.map(drop)
}

impl<R, N, L, M, C, D> Up<'_, R, N, L, M, C, D>
where
    R: Radios + Send + Sync,
    N: Namespaces + Send,
    L: Links + Send + Sync,
    M: Medium + Send,
    C: Containers + Sync,
    D: Radar + Send,
{
    /// What completes if the medium stops while the testbed is up, and the play of `script` from
    /// `start`, the run's t = 0 (ADR-105): the links following the nodes and the events at their
    /// times, each written into `log`, which returns only if an update, an event or a row fails
    /// ([`play`]). The script is the run's one, so the run is played once.
    pub(crate) fn hold_from<'a>(
        &'a mut self,
        script: Script,
        start: Instant,
        log: &'a mut EventLog,
    ) -> (
        &'a mut MediumWatch,
        impl Future<Output = Result<Infallible, PlayError>> + Send + 'a,
    ) {
        let Self {
            ports,
            built:
                Built {
                    medium: air,
                    namespaces,
                    containers,
                },
            medium,
            nodes,
            ..
        } = self;
        let targets = Targets {
            radios: &ports.radios,
            links: &ports.links,
            radar: &mut ports.radar,
            containers: &ports.containers,
            prepared: containers,
            namespaces,
            nodes,
        };
        let Script { mut links, events } = script;
        let played = async move { play(air, &mut links, &events, targets, log, start).await };
        (medium, played)
    }

    /// Removes the testbed: the containers, all at once, then the radios, then the namespaces in
    /// the reverse of their order, then the medium. A step that fails does not stop the others.
    ///
    /// # Errors
    /// [`TeardownFailed`] with every step that failed.
    ///
    /// # Cancel safety
    /// Not cancel-safe: a removal dropped half way leaves the rest until `skein-sim clean` removes
    /// it.
    pub(crate) async fn down(self) -> Result<(), TeardownFailed> {
        let Self {
            _lock,
            ports,
            built,
            medium: _,
            nodes: _,
            not_down,
        } = self;
        // Removed: nothing to log when the guard goes.
        std::mem::forget(not_down);
        let report = remove(ports, built).await;
        match NonEmpty::try_from_vec(report).ok() {
            None => {
                info!("testbed down");
                Ok(())
            }
            Some(failures) => Err(TeardownFailed(failures)),
        }
    }
}

/// Removes what `built` holds: its containers at once, then the radios, then its namespaces in
/// reverse, then its medium; returns the steps that failed.
async fn remove<R, N, L, M, C, D>(
    ports: Ports<R, N, L, M, C, D>,
    built: Built<M::Started, C::Prepared>,
) -> Vec<RemovalFailed>
where
    R: Radios + Send,
    N: Namespaces + Send,
    M: Medium + Send,
    C: Containers + Sync,
{
    let Ports {
        radios,
        namespaces: mut port,
        links: _,
        mut medium,
        containers,
        radar: _,
    } = ports;
    let containers = &containers;
    let removals = built
        .containers
        .into_iter()
        .map(|(node, container)| async move {
            containers
                .remove(container)
                .await
                .map_err(|e| (Removal::Container(node), e))
        });
    let mut failures: Vec<RemovalFailed> = join_all(removals)
        .await
        .into_iter()
        .filter_map(Result::err)
        .map(RemovalFailed::from)
        .collect();
    if let Err(source) = radios.destroy_all().await {
        failures.push(RemovalFailed {
            step: Removal::Radios,
            source,
        });
    }
    for netns in built.namespaces.into_iter().rev() {
        let step = Removal::Namespace(netns.netns());
        if let Err(source) = port.delete(netns).await {
            failures.push(RemovalFailed { step, source });
        }
    }
    if let Err(source) = medium.stop(built.medium).await {
        failures.push(RemovalFailed {
            step: Removal::Medium,
            source,
        });
    }
    failures
}

/// What an earlier run left and [`clean`](super::session::clean) removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftovers {
    /// The nodes whose containers it left.
    pub containers: Vec<NodeId>,
    /// Its namespaces.
    pub namespaces: Vec<Netns>,
    /// Its medium.
    pub medium: MediumLeftover,
}

/// Removes what an earlier run left, under the run's lock, so never what a run that is active
/// holds: a run that was killed cannot stop its containers, remove its namespaces or stop its
/// medium. Its radios died with it.
///
/// # Errors
/// [`CleanFailed`] if the containers or the namespaces cannot be listed, or with every leftover that
/// could not be removed.
pub(crate) async fn clean<C, N, M>(
    _lock: &RunLock,
    containers: &C,
    namespaces: &mut N,
    medium: &mut M,
) -> Result<Leftovers, CleanFailed>
where
    C: Containers + Sync,
    N: Namespaces + Send,
    M: Medium + Send,
{
    // Both listed before anything is removed, so a listing that fails loses no removal's failure.
    let left_containers = containers
        .list()
        .await
        .map_err(CleanFailed::ListContainers)?;
    let leftovers = namespaces
        .list()
        .await
        .map_err(CleanFailed::ListNamespaces)?;
    let removals = left_containers.iter().map(|&node| async move {
        warn!(%node, "removing a container an earlier run left");
        containers
            .remove_leftover(node)
            .await
            .map_err(|e| (Removal::Container(node), e))
    });
    let mut failures: Vec<RemovalFailed> = join_all(removals)
        .await
        .into_iter()
        .filter_map(Result::err)
        .map(RemovalFailed::from)
        .collect();
    for &netns in &leftovers {
        warn!(%netns, "removing a namespace an earlier run left");
        if let Err(source) = namespaces.delete_leftover(netns).await {
            failures.push(RemovalFailed {
                step: Removal::Namespace(netns),
                source,
            });
        }
    }
    let medium = match medium.clean().await {
        Ok(medium) => medium,
        Err(source) => {
            let failed = RemovalFailed {
                step: Removal::Medium,
                source,
            };
            return Err(CleanFailed::Remove(NonEmpty::from_vec_push(
                failures, failed,
            )));
        }
    };
    match NonEmpty::try_from_vec(failures) {
        Ok(failures) => Err(CleanFailed::Remove(failures)),
        Err(_) => Ok(Leftovers {
            containers: left_containers,
            namespaces: leftovers,
            medium,
        }),
    }
}

/// A step of building the testbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Starting the medium.
    StartMedium,
    /// Creating a namespace.
    AddNamespace(Netns),
    /// Creating a radio.
    CreateRadio(Radio),
    /// Reading a radio's `card_max`.
    ReadCardMax(Radio),
    /// Moving a radio into its node's namespace.
    MoveRadio(Radio),
    /// Creating a node's EUD link.
    AddEudLink(NodeId),
    /// Setting every link's SNR at t = 0 in the medium.
    SetLinks,
    /// Writing a node's container's files.
    PrepareContainer(NodeId),
    /// Booting a node's container.
    BootContainer(NodeId),
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StartMedium => f.write_str("starting the medium (wmediumd)"),
            Self::AddNamespace(netns) => write!(f, "creating network namespace {netns}"),
            Self::CreateRadio(radio) => write!(f, "creating radio {radio}"),
            Self::ReadCardMax(radio) => write!(f, "reading the card_max of radio {radio}"),
            Self::MoveRadio(radio) => {
                write!(f, "moving radio {radio} into {}", Netns::Node(radio.node()))
            }
            Self::AddEudLink(node) => write!(f, "creating the EUD link of node {node}"),
            Self::SetLinks => f.write_str("setting every link's SNR in the medium"),
            Self::PrepareContainer(node) => {
                write!(f, "writing the files of the container of node {node}")
            }
            Self::BootContainer(node) => write!(f, "booting the container of node {node}"),
        }
    }
}

/// A step of removing the testbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Stopping a node's container and removing its files.
    Container(NodeId),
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
            Self::Container(node) => write!(f, "removing the container of node {node}"),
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

impl From<(Removal, PortError)> for RemovalFailed {
    fn from((step, source): (Removal, PortError)) -> Self {
        Self { step, source }
    }
}

impl RemovalFailed {
    /// Stable, low-cardinality label for logs and metrics: the step.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self.step {
            Removal::Container(_) => "remove-container",
            Removal::Radios => "destroy-radios",
            Removal::Namespace(_) => "remove-namespace",
            Removal::Medium => "stop-medium",
        }
    }
}

/// Building the testbed failed; what was built before is removed.
#[derive(Debug, Error)]
#[error("{step}")]
pub struct SetupFailed {
    /// The step that failed.
    pub(crate) step: Step,
    /// Why.
    #[source]
    pub(crate) source: PortError,
    /// The removal steps that failed while undoing the steps before; none if all went.
    pub rollback: Vec<RemovalFailed>,
}

/// Removing the testbed failed in some steps; the others were done.
#[derive(Debug, Error)]
#[error("{} step(s) of removing the testbed failed", .0.len())]
pub struct TeardownFailed(pub NonEmpty<RemovalFailed>);

impl TeardownFailed {
    /// Stable, low-cardinality label for logs and metrics: the first step that failed.
    #[must_use]
    pub(crate) fn kind(&self) -> &'static str {
        self.0.first().kind()
    }
}

/// The leftovers of an earlier run could not all be removed.
#[derive(Debug, Error)]
pub enum CleanFailed {
    /// The containers could not be listed.
    #[error("listing node containers")]
    ListContainers(#[source] PortError),
    /// The namespaces could not be listed.
    #[error("listing network namespaces")]
    ListNamespaces(#[source] PortError),
    /// Some could not be removed.
    #[error("{} leftover(s) could not be removed", .0.len())]
    Remove(NonEmpty<RemovalFailed>),
}

impl CleanFailed {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::ListContainers(_) => "list-containers",
            Self::ListNamespaces(_) => "list-namespaces",
            Self::Remove(failures) => failures.first().kind(),
        }
    }
}

impl SetupFailed {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self.step {
            Step::StartMedium => "start-medium",
            Step::AddNamespace(_) => "add-namespace",
            Step::CreateRadio(_) => "create-radio",
            Step::ReadCardMax(_) => "read-card-max",
            Step::MoveRadio(_) => "move-radio",
            Step::AddEudLink(_) => "add-eud-link",
            Step::SetLinks => "set-links",
            Step::PrepareContainer(_) => "prepare-container",
            Step::BootContainer(_) => "boot-container",
        }
    }
}

#[cfg(test)]
mod tests;
