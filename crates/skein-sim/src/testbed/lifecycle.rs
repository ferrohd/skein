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
//! every link's SNR is set once every radio exists (ADR-105), from the link plan with every
//! radio's `card_max`: a radio without one fails the setup, so no link runs on a TX power without
//! its card's limit, nor on wmediumd's default SNR. The containers come last, once every
//! node's radios and EUD link are in its namespace, as a node's hardware is there before it boots:
//! every container's files first, then every boot at once. Removal stops the containers first,
//! then takes every node's interfaces out of their masters, then destroys the radios, every node's
//! at once, wherever they are, then the namespaces with the interfaces in them, then stops the
//! medium (ADR-158): out of `bat0` first, a node's radios go in milliseconds, not in the ~1.3 s per
//! radio batman-adv holds an interface it unlinks as it goes (#540). hwsim deletes a radio by name
//! only from the namespace it is in (`hwsim_del_radio_nl`), so radios are created to die with a
//! socket of their node's (ADR-108): closing them all destroys every radio, and a power-off closes
//! its node's alone.
//!
//! Each port operation is all or nothing and returns what it made (ports.rs); a setup keeps those
//! in its ledger, each node's namespaces together, and its removal gives each back to the operation
//! that undoes it. So a removal undoes exactly what was done: a medium that refused to start is not
//! stopped, and a container whose files were never written is not removed. A testbed that is up
//! keeps each node whole, its namespaces with its container ([`UpNodes`]), and the run's events are
//! placed on those nodes once, when it is built, so the play finds whatever an event acts on.
//!
//! A setup, a removal and `clean` each run in a span of their own (`up`, `down` or `rollback`,
//! `clean`), each node's part of a setup in one with the node (`node`), and each step in one with
//! what it does and what it acts on (`step`), so what a port logs names them.
//!
//! A setup measures itself (ADR-223): how long it took until the testbed was up, and each node's
//! boot from the start of the boots until its container's start job ended, which its testbed keeps
//! ([`Up::setup`]) for the run's `run.toml`.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::time::Duration;

use futures::future::{join_all, try_join_all};
use skein_common::identity::NodeId;
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Khz, TxLevel};
use skein_sim_model::link::{CardMaxMissing, CardedLinkPlan, LinkPlan};
use thiserror::Error;
use tokio::time::Instant;
use tracing::{Instrument as _, Span, debug, error, info, info_span, instrument, warn};

use super::air::{LinkUpdates, directions};
use super::clock::since;
use super::events::{EventLog, PlayError, Targets, Unplaced, UpNode, UpNodes, play};
use super::lock::RunLock;
use super::plan::{EudVeth, Netns, NodeBed, Plan, Radio};
use super::ports::{
    Air as _, ContainerError, Containers, Entrances, LeftoverContainers, LeftoverMedium,
    LeftoverNamespaces, LinkEvents as _, Links, Medium, MediumLeftover, MediumWatch, Namespaces,
    NetnsError, NetnsFd, NotHeld, PlacedVeth, PortError, PortSet, Prepared, Radios,
};
use super::wmediumd::WmediumdConfig;
use crate::as_dyn_error;
use crate::output::Setup;

/// The systems the testbed drives, of the port set `P`.
#[derive(Debug)]
pub(crate) struct Ports<P: PortSet> {
    /// hwsim radios.
    pub(crate) radios: P::Radios,
    /// Network namespaces.
    pub(crate) namespaces: P::Namespaces,
    /// Network interfaces.
    pub(crate) links: P::Links,
    /// The medium: wmediumd.
    pub(crate) medium: P::Medium,
    /// The nodes' containers.
    pub(crate) containers: P::Containers,
    /// The radios' radar.
    pub(crate) radar: P::Radar,
}

/// A testbed that is up: the medium runs with every link set, every node's namespaces, radios and
/// EUD link exist, and every node's container has booted. It borrows the run's lock exclusively,
/// which stays taken until the testbed is gone: a second testbed, or `clean`, under the same lock
/// while it is up does not compile (E0499). Dropped without [`Up::down`], it logs an error: what
/// it built stays until `skein-sim clean` removes it.
#[derive(Debug)]
#[must_use = "the testbed stays up until `down` removes it"]
pub(crate) struct Up<'l, P: PortSet> {
    /// Held, not read: one run per simhost (ADR-093 item 5).
    _lock: &'l mut RunLock,
    ports: Ports<P>,
    /// The medium, started: its links are what the play sets.
    air: <P::Medium as Medium>::Started,
    /// Every node, with its namespaces and its container, and the run's events placed on them:
    /// what the play acts on, and a power-on builds again.
    nodes: UpNodes<Prepared<P>>,
    /// Completes if the medium stops.
    medium: MediumWatch,
    /// How long it took to come up, and each node's boot.
    setup: Setup,
    not_down: NotDown,
}

/// What a hold plays (ADR-105, ADR-107): the links as set at t = 0, which follow the nodes from
/// then on; the events it plays are the testbed's own, placed on its nodes ([`UpNodes`]). Only
/// [`up`] makes one, and [`Up::hold_from`] takes it: a second hold, which would play every event
/// again from a new t = 0, has none to take (E0382, so it must never be `Clone`).
#[derive(Debug)]
pub(crate) struct Script {
    links: LinkUpdates,
}

/// What the setup made of a node before its container: its part of the plan, and its namespaces,
/// its own and, for a node with an EUD, its EUD's once made.
#[derive(Debug)]
struct NodeBuilt {
    bed: NodeBed,
    own: NetnsFd,
    eud: Option<NetnsFd>,
}

/// What the setup made of a node, which its removal takes back: what it built, and its container
/// once prepared.
#[derive(Debug)]
struct NodeLedger<C> {
    built: NodeBuilt,
    container: Option<C>,
}

impl<C> NodeLedger<C> {
    /// A node whose container was not prepared.
    const fn unprepared(built: NodeBuilt) -> Self {
        Self {
            built,
            container: None,
        }
    }

    /// A node of a testbed that was up, for its removal.
    fn of_up(up: UpNode<C>) -> Self {
        let (bed, own, eud, container) = up.into_parts();
        Self {
            built: NodeBuilt { bed, own, eud },
            container: Some(container),
        }
    }
}

/// What a setup built after its medium started: the medium, and what it made of each node, in the
/// plan's order, which its undo takes back. The radios are the radios port's own, which destroys
/// them all.
#[derive(Debug)]
struct Built<P: PortSet> {
    medium: <P::Medium as Medium>::Started,
    nodes: Vec<NodeLedger<Prepared<P>>>,
}

impl<P: PortSet> Built<P> {
    /// The medium, started, and `nodes`, whose containers were not prepared.
    fn unprepared(medium: <P::Medium as Medium>::Started, nodes: Vec<NodeBuilt>) -> Self {
        Self {
            medium,
            nodes: nodes.into_iter().map(NodeLedger::unprepared).collect(),
        }
    }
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
/// node's container's files, then every container's boot at once. Returns the testbed, with how
/// long it took and each boot (ADR-223), and the script its hold plays.
///
/// # Errors
/// [`SetupFailed`] at the first step that fails, after removing everything built before it; a
/// radio of the plan's link plan whose `card_max` was not read fails reading it. All containers'
/// files are written, even after one fails; of the boots, the first that fails ends the wait for
/// the others.
///
/// # Cancel safety
/// Not cancel-safe: a setup dropped half way leaves what it built (but the radios, which go with
/// the radios port's sockets) until `skein-sim clean` removes it. `skein-sim run` never drops one.
#[instrument(name = "up", skip_all, fields(nodes = plan.nodes().len()))]
pub(crate) async fn up<'l, P: PortSet>(
    lock: &'l mut RunLock,
    plan: &Plan,
    mut ports: Ports<P>,
) -> Result<(Up<'l, P>, Script), SetupFailed> {
    let began = Instant::now();
    let config = WmediumdConfig::of(plan);
    let started = ports
        .medium
        .start(&config)
        .instrument(Step::StartMedium.span())
        .await;
    let (started, watch) = match started {
        Ok(started) => started,
        // A start is all or nothing: there is nothing to undo.
        Err(source) => {
            return Err(SetupFailed {
                step: Step::StartMedium,
                source: PortError::from(source).into(),
                rollback: Vec::new(),
            });
        }
    };
    let mut medium = started;
    let mut nodes = Vec::new();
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
        if let Err((step, source)) = build_node(node, &mut ports, &mut nodes, &mut radios).await {
            return Err(undo(step, source.into(), ports, Built::unprepared(medium, nodes)).await);
        }
        debug!(node = %node.id(), "node built");
    }
    let mut links = match carded(plan.links(), &cards) {
        Ok(carded) => LinkUpdates::new(carded),
        Err((step, source)) => {
            let built = Built::unprepared(medium, nodes);
            return Err(undo(step, source, ports, built).await);
        }
    };
    let initial = links.changes_at(Duration::ZERO);
    let set = medium.set(&initial).instrument(Step::SetLinks.span()).await;
    if let Err(source) = set {
        let built = Built::unprepared(medium, nodes);
        let source = PortError::from(source).into();
        return Err(undo(Step::SetLinks, source, ports, built).await);
    }
    info!(links = directions(&initial), "links set");
    let (nodes, boots) = match prepare_and_boot(plan, &ports.containers, nodes).await {
        Ok(booted) => booted,
        Err((step, source, nodes)) => {
            return Err(undo(step, source.into(), ports, Built { medium, nodes }).await);
        }
    };
    let nodes = match UpNodes::place(nodes, plan.events()) {
        Ok(nodes) => nodes,
        Err((source, nodes)) => {
            let nodes = nodes.into_iter().map(NodeLedger::of_up).collect();
            let built = Built { medium, nodes };
            return Err(undo(Step::PlaceEvents, source.into(), ports, built).await);
        }
    };
    let setup = Setup {
        took: since(began),
        boots,
    };
    info!(
        nodes = plan.nodes().len(),
        took_ms = setup.took.as_millis(),
        slowest_boot_ms = setup.boots.values().max().map(Duration::as_millis),
        "testbed up"
    );
    let up = Up {
        _lock: lock,
        ports,
        air: medium,
        nodes,
        medium: watch,
        setup,
        not_down: NotDown,
    };
    Ok((up, Script { links }))
}

/// The failure of `step`, once what `built` holds is removed.
async fn undo<P: PortSet>(
    step: Step,
    source: StepError,
    ports: Ports<P>,
    built: Built<P>,
) -> SetupFailed {
    let rollback = remove(ports, built)
        .instrument(info_span!("rollback"))
        .await;
    SetupFailed {
        step,
        source,
        rollback,
    }
}

/// `links` with each radio's `card_max` as the setup read it into `cards`: a radio without one fails
/// reading it, so no link runs without its card's limit.
fn carded(
    links: &LinkPlan,
    cards: &BTreeMap<Radio, TxLevel>,
) -> Result<CardedLinkPlan, (Step, StepError)> {
    links
        .clone()
        .with_cards(|node, band| cards.get(&Radio::new(node, band)).copied())
        .map_err(|missing| {
            let step = Step::ReadCardMax(Radio::new(missing.node, missing.band));
            (step, missing.into())
        })
}

/// The radios whose `card_max` is read, with the frequency of each, and the levels read so far.
struct RadioCards<'a> {
    channels: &'a BTreeMap<Radio, Khz>,
    cards: &'a mut BTreeMap<Radio, TxLevel>,
}

/// Builds one node, recording what it makes in its entry of `nodes`, and each `card_max` it reads
/// in `radios`.
#[instrument(name = "node", skip_all, fields(node = %node.id()))]
async fn build_node<P: PortSet>(
    node: &NodeBed,
    ports: &mut Ports<P>,
    nodes: &mut Vec<NodeBuilt>,
    radios: &mut RadioCards<'_>,
) -> Result<(), (Step, PortError)> {
    let own = add_namespace(&mut ports.namespaces, node.netns()).await?;
    let eud = match node.eud_link() {
        None => None,
        Some(link) => match add_namespace(&mut ports.namespaces, link.eud_end().netns()).await {
            Ok(netns) => Some((link, netns)),
            Err(failed) => {
                nodes.push(NodeBuilt {
                    bed: node.clone(),
                    own,
                    eud: None,
                });
                return Err(failed);
            }
        },
    };
    let filled = fill_node(node, ports, &own, eud.as_ref(), radios).await;
    nodes.push(NodeBuilt {
        bed: node.clone(),
        own,
        eud: eud.map(|(_, netns)| netns),
    });
    filled
}

/// Makes the namespace `netns`.
async fn add_namespace<N: Namespaces>(
    port: &mut N,
    netns: Netns,
) -> Result<NetnsFd, (Step, PortError)> {
    let step = Step::AddNamespace(netns);
    port.add(netns)
        .instrument(step.span())
        .await
        .map_err(|e| (step, e.into()))
}

/// Gives a node whose namespaces exist its radios, moved into `own` once the `card_max` of those
/// in `radios` is read, and its EUD link to `eud`.
async fn fill_node<P: PortSet>(
    node: &NodeBed,
    ports: &Ports<P>,
    own: &NetnsFd,
    eud: Option<&(EudVeth, NetnsFd)>,
    radios: &mut RadioCards<'_>,
) -> Result<(), (Step, PortError)> {
    for radio in node.radios() {
        let creating = Step::CreateRadio(radio);
        let created = ports
            .radios
            .create(radio)
            .instrument(creating.span())
            .await
            .map_err(|e| (creating, e.into()))?;
        // A band that is down has no channel, and its radio no link.
        if let Some(&frequency) = radios.channels.get(&radio) {
            let reading = Step::ReadCardMax(radio);
            let level = ports
                .radios
                .card_max(&created, frequency)
                .instrument(reading.span())
                .await
                .map_err(|e| (reading, e.into()))?;
            info!(%radio, mhz = %frequency, card_max = %level, "card_max");
            radios.cards.insert(radio, level);
        }
        let moving = Step::MoveRadio(radio);
        let placed = own.place(created).map_err(|e| (moving, e.into()))?;
        ports
            .radios
            .move_to(placed)
            .instrument(moving.span())
            .await
            .map_err(|e| (moving, e.into()))?;
    }
    if let Some((link, netns)) = eud {
        let adding = Step::AddEudLink(node.id());
        let placed = PlacedVeth::new(*link, own, netns).map_err(|e| (adding, e.into()))?;
        ports
            .links
            .add_eud_link(placed)
            .instrument(adding.span())
            .await
            .map_err(|e| (adding, e.into()))?;
    }
    Ok(())
}

/// The nodes of a testbed whose containers booted, each whole, and each one's boot.
type Booted<C> = (Vec<UpNode<C>>, BTreeMap<NodeId, Duration>);

/// Writes the files of every node's container in `nodes`, each in full or not at all and none given
/// up half way, then boots them all at once. Returns the nodes, each whole ([`UpNode`]), and how
/// long each boot took, from the start of the boots until its container's start job ended; or the
/// first step that failed, with every node's entry, its container in it once prepared, for the
/// removal. A boot that is given up when another fails is undone with the prepared container.
async fn prepare_and_boot<C: Containers + Sync>(
    plan: &Plan,
    port: &C,
    nodes: Vec<NodeBuilt>,
) -> Result<Booted<C::Prepared>, (Step, PortError, Vec<NodeLedger<C::Prepared>>)> {
    let preparing = nodes.into_iter().map(|built| async move {
        let span = Step::PrepareContainer(built.bed.id()).span();
        let prepared = port
            .prepare(plan.container(&built.bed))
            .instrument(span)
            .await;
        (built, prepared)
    });
    let mut failed: Option<(Step, PortError)> = None;
    let mut entries = Vec::new();
    for (built, prepared) in join_all(preparing).await {
        let node = built.bed.id();
        let (step, source, entry) = match prepared {
            Ok(container) => match UpNode::new(built.bed, built.own, built.eud, container) {
                Ok(up) => {
                    entries.push(Ok(up));
                    continue;
                }
                Err(unplaced) => {
                    let Unplaced {
                        misplaced,
                        bed,
                        own,
                        eud,
                        container,
                    } = *unplaced;
                    let entry = NodeLedger {
                        built: NodeBuilt { bed, own, eud },
                        container: Some(container),
                    };
                    (Step::PlaceNode(node), misplaced.into(), entry)
                }
            },
            Err(source) => (
                Step::PrepareContainer(node),
                source.into(),
                NodeLedger::unprepared(built),
            ),
        };
        entries.push(Err(entry));
        if failed.is_none() {
            failed = Some((step, source));
        } else {
            warn!(
                %node,
                %step,
                error = as_dyn_error(&source),
                kind = source.kind(),
                "preparing a node failed too"
            );
        }
    }
    if let Some((step, source)) = failed {
        let nodes = entries
            .into_iter()
            .map(|entry| match entry {
                Ok(up) => NodeLedger::of_up(up),
                Err(unprepared) => unprepared,
            })
            .collect();
        return Err((step, source, nodes));
    }
    // None failed: every entry is a whole node.
    let nodes: Vec<UpNode<C::Prepared>> = entries.into_iter().filter_map(Result::ok).collect();
    let booting = Instant::now();
    let boots = nodes.iter().map(|up| async move {
        let node = up.id();
        let step = Step::BootContainer(node);
        port.boot(up.container())
            .instrument(step.span())
            .await
            .map_err(|e| (step, PortError::from(e)))?;
        Ok((node, since(booting)))
    });
    match try_join_all(boots).await {
        Ok(boots) => Ok((nodes, boots.into_iter().collect())),
        Err((step, source)) => {
            let nodes = nodes.into_iter().map(NodeLedger::of_up).collect();
            Err((step, source, nodes))
        }
    }
}

impl<P: PortSet> Up<'_, P> {
    /// The entrances of its namespaces, for the run's recorders.
    pub(crate) fn entrances(&self) -> Entrances {
        Entrances::of(self.nodes.namespaces())
    }

    /// How long it took to come up, and each node's boot (ADR-223).
    pub(crate) const fn setup(&self) -> &Setup {
        &self.setup
    }

    /// What completes if the medium stops while the testbed is up, and the play of `script` from
    /// `start`, the run's t = 0 (ADR-105): the links following the nodes and the events at their
    /// times, each written into `log`, which returns only if an update, an event or a row fails
    /// ([`play`]). The events are the testbed's own, on its nodes; the script is the run's one, so
    /// the run is played once.
    pub(crate) fn hold_from<'a>(
        &'a mut self,
        script: Script,
        start: Instant,
        log: &'a mut EventLog,
    ) -> (
        &'a MediumWatch,
        impl Future<Output = Result<Infallible, PlayError>> + Send + 'a,
    ) {
        let Self {
            ports,
            air,
            nodes,
            medium,
            ..
        } = self;
        let Script { mut links } = script;
        let (radios, eud_links, containers) = (&ports.radios, &ports.links, &ports.containers);
        let radar = &mut ports.radar;
        let played = async move {
            let targets: Targets<'_, P> = Targets {
                radios,
                links: eud_links,
                radar,
                containers,
                nodes,
            };
            play(air, &mut links, targets, log, start).await
        };
        (medium, played)
    }

    /// What it holds, as its removal takes it back; the error its drop would log is not logged.
    fn dismantle(self) -> (Ports<P>, Built<P>) {
        let Self {
            _lock,
            ports,
            air,
            nodes,
            medium: _,
            setup: _,
            not_down,
        } = self;
        // Removed: nothing to log when the guard goes.
        std::mem::forget(not_down);
        let built = Built {
            medium: air,
            nodes: nodes
                .into_nodes()
                .into_iter()
                .map(NodeLedger::of_up)
                .collect(),
        };
        (ports, built)
    }

    /// Removes the testbed: the containers, all at once, then every node's interfaces out of their
    /// masters, then the radios, every node's at once, then the namespaces in the reverse of their
    /// order, then the medium (ADR-158). A step that fails does not stop the others.
    ///
    /// # Errors
    /// [`TeardownFailed`] with every step that failed.
    ///
    /// # Cancel safety
    /// Not cancel-safe: a removal dropped half way leaves the rest until `skein-sim clean` removes
    /// it.
    #[instrument(name = "down", skip_all)]
    pub(crate) async fn down(self) -> Result<(), TeardownFailed> {
        let (ports, built) = self.dismantle();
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

/// Removes what `built` holds: its containers at once, then every node's interfaces out of their
/// masters, then the radios, then its namespaces in reverse, then its medium (ADR-158); returns the
/// steps that failed.
async fn remove<P: PortSet>(ports: Ports<P>, built: Built<P>) -> Vec<RemovalFailed> {
    let Ports {
        radios,
        namespaces: mut port,
        links,
        mut medium,
        containers,
        radar: _,
    } = ports;
    let Built {
        medium: started,
        mut nodes,
    } = built;
    let containers = &containers;
    let prepared: Vec<(NodeId, Prepared<P>)> = nodes
        .iter_mut()
        .filter_map(|node| Some((node.built.bed.id(), node.container.take()?)))
        .collect();
    let removals = prepared.into_iter().map(|(node, container)| async move {
        let step = Removal::Container(node);
        containers
            .remove(container)
            .instrument(step.span())
            .await
            .map_err(|e| (step, e))
    });
    let mut failures: Vec<RemovalFailed> = join_all(removals)
        .await
        .into_iter()
        .filter_map(Result::err)
        .map(RemovalFailed::from)
        .collect();
    for node in &nodes {
        let step = Removal::Detach(node.built.bed.id());
        if let Err(source) = links
            .detach_node(&node.built.own)
            .instrument(step.span())
            .await
        {
            failures.push(RemovalFailed::from((step, source)));
        }
    }
    let step = Removal::Radios;
    if let Err(source) = radios.destroy_all().instrument(step.span()).await {
        failures.push(RemovalFailed::from((step, source)));
    }
    // The reverse of their order: a node's EUD's, then its own.
    for node in nodes.into_iter().rev() {
        let NodeBuilt { own, eud, .. } = node.built;
        for netns in eud.into_iter().chain([own]) {
            let step = Removal::Namespace(netns.netns());
            if let Err(source) = port.delete(netns).instrument(step.span()).await {
                failures.push(RemovalFailed::from((step, source)));
            }
        }
    }
    let step = Removal::Medium;
    if let Err(source) = medium.stop(started).instrument(step.span()).await {
        failures.push(RemovalFailed::from((step, source)));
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
#[instrument(name = "clean", skip_all)]
pub(crate) async fn clean<C, N, M>(
    _lock: &mut RunLock,
    containers: &C,
    namespaces: &mut N,
    medium: &mut M,
) -> Result<Leftovers, CleanFailed>
where
    C: LeftoverContainers + Sync,
    N: LeftoverNamespaces,
    M: LeftoverMedium,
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
        let step = Removal::Container(node);
        containers
            .remove_leftover(node)
            .instrument(step.span())
            .await
            .map_err(|e| (step, e))
    });
    let mut failures: Vec<RemovalFailed> = join_all(removals)
        .await
        .into_iter()
        .filter_map(Result::err)
        .map(RemovalFailed::from)
        .collect();
    for &netns in &leftovers {
        warn!(%netns, "removing a namespace an earlier run left");
        let step = Removal::Namespace(netns);
        let deleted = namespaces
            .delete_leftover(netns)
            .instrument(step.span())
            .await;
        if let Err(source) = deleted {
            failures.push(RemovalFailed::from((step, source)));
        }
    }
    let step = Removal::Medium;
    let medium = match medium.clean().instrument(step.span()).await {
        Ok(medium) => medium,
        Err(source) => {
            let failed = RemovalFailed::from((step, source));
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
    /// Making a node of the testbed from what was built of it: its namespaces with its plan.
    PlaceNode(NodeId),
    /// Placing the run's events on the testbed's nodes.
    PlaceEvents,
}

impl Step {
    /// Stable, low-cardinality label for logs and metrics: what the step does.
    const fn kind(self) -> &'static str {
        match self {
            Self::StartMedium => "start-medium",
            Self::AddNamespace(_) => "add-namespace",
            Self::CreateRadio(_) => "create-radio",
            Self::ReadCardMax(_) => "read-card-max",
            Self::MoveRadio(_) => "move-radio",
            Self::AddEudLink(_) => "add-eud-link",
            Self::SetLinks => "set-links",
            Self::PrepareContainer(_) => "prepare-container",
            Self::BootContainer(_) => "boot-container",
            Self::PlaceNode(_) => "place-node",
            Self::PlaceEvents => "place-events",
        }
    }

    /// The span it runs in: what it does, and what it acts on.
    fn span(self) -> Span {
        let kind = self.kind();
        match self {
            Self::StartMedium | Self::SetLinks | Self::PlaceEvents => info_span!("step", %kind),
            Self::AddNamespace(netns) => info_span!("step", %kind, %netns),
            Self::CreateRadio(radio) | Self::ReadCardMax(radio) | Self::MoveRadio(radio) => {
                info_span!("step", %kind, %radio)
            }
            Self::AddEudLink(node)
            | Self::PrepareContainer(node)
            | Self::BootContainer(node)
            | Self::PlaceNode(node) => info_span!("step", %kind, %node),
        }
    }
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
            Self::PlaceNode(node) => write!(f, "placing node {node} in its namespaces"),
            Self::PlaceEvents => f.write_str("placing the run's events on the testbed's nodes"),
        }
    }
}

/// A step of removing the testbed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Stopping a node's container and removing its files.
    Container(NodeId),
    /// Taking a node's interfaces out of their masters (ADR-158).
    Detach(NodeId),
    /// Destroying the radios.
    Radios,
    /// Removing a namespace.
    Namespace(Netns),
    /// Stopping the medium.
    Medium,
}

impl Removal {
    /// Stable, low-cardinality label for logs and metrics: what the step does.
    const fn kind(self) -> &'static str {
        match self {
            Self::Container(_) => "remove-container",
            Self::Detach(_) => "detach-node",
            Self::Radios => "destroy-radios",
            Self::Namespace(_) => "remove-namespace",
            Self::Medium => "stop-medium",
        }
    }

    /// The span it runs in: what it does, and what it acts on.
    fn span(self) -> Span {
        let kind = self.kind();
        match self {
            Self::Container(node) | Self::Detach(node) => info_span!("step", %kind, %node),
            Self::Radios | Self::Medium => info_span!("step", %kind),
            Self::Namespace(netns) => info_span!("step", %kind, %netns),
        }
    }
}

impl fmt::Display for Removal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Container(node) => write!(f, "removing the container of node {node}"),
            Self::Detach(node) => write!(f, "taking node {node}'s interfaces out of their masters"),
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

impl<E: Into<PortError>> From<(Removal, E)> for RemovalFailed {
    fn from((step, source): (Removal, E)) -> Self {
        Self {
            step,
            source: source.into(),
        }
    }
}

impl RemovalFailed {
    /// Stable, low-cardinality label for logs and metrics: the step.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        self.step.kind()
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
    pub(crate) source: StepError,
    /// The removal steps that failed while undoing the steps before; none if all went.
    pub rollback: Vec<RemovalFailed>,
}

/// Why a step of building the testbed failed.
#[derive(Debug, Error)]
pub(crate) enum StepError {
    /// A port could not do it.
    #[error(transparent)]
    Port(#[from] PortError),
    /// A radio of the run's link plan has no `card_max` read: its links have no TX power (05 §2.3).
    #[error(transparent)]
    CardMaxMissing(#[from] CardMaxMissing),
    /// An event of the run names a namespace the testbed does not hold.
    #[error(transparent)]
    NotHeld(#[from] NotHeld),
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
    ListContainers(#[source] ContainerError),
    /// The namespaces could not be listed.
    #[error("listing network namespaces")]
    ListNamespaces(#[source] NetnsError),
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
    /// Stable, low-cardinality label for logs and metrics: the step.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        self.step.kind()
    }
}

#[cfg(test)]
mod tests;
