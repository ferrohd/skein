// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's events on the testbed (08 §2.4, ADR-092, ADR-107, ADR-108). [`play`] keeps the links
//! in wmediumd following the nodes every [`UPDATE_PERIOD`] (ADR-105) and does each event at its
//! time from the run's t = 0:
//! - **link events and jammers:** the links they change are set at once, when the event is done,
//!   not at the next tick; a jammer's end is a cue of its own. What they do is part of the link
//!   plan (`Impairments`), so events at t = 0 are already in the links set before the boot;
//! - **`eud_attach`, `eud_detach`:** the EUD's end of its link up or down, so the node's EUD port
//!   gets or loses its carrier, as when the EUD was plugged in at the start;
//! - **a node's power** ([`Step`], ADR-108): off, the node leaves the air (its links cut, its EUD
//!   port down), then its interfaces leave their masters, its radios are destroyed and its
//!   namespace is cleared to what the setup made in it; on, its radios are made again, its
//!   container boots, and then its links come back. Not before: until its interfaces exist, a
//!   peer that still counts it as one would get wmediumd's acknowledgements, which follow the
//!   link alone, for frames nobody receives;
//!   - **`crash`:** off at once, then every process of its container killed, then cleared;
//!   - **`node_down`:** its container shut down, then off and cleared;
//!   - **`node_up`:** its radios, its boot, then on the air;
//!   - **`reboot`:** `node_down`, then `node_up`;
//! - **`radar`:** a radar pulse on the node's `mesh5` radio;
//! - **uplink events:** logged; they are placeholders until S6.01 gives the gateways a WAN.
//!
//! What each event acts on is found when the testbed is built ([`UpNodes::place`]): an event of a
//! node names it by its place among the testbed's nodes ([`UpNode`]), each with its namespaces and
//! its container, and what it does there is decided then, so the play never looks for something
//! the testbed lacks.
//!
//! A node's power events and its radar take their turn on the node: each starts once the one
//! before is done, as a node boots before its radio detects anything. The steps that take a while,
//! its container's jobs (a shutdown, a crash, a boot) and its clear and build, run while the play
//! goes on, so neither the ticks nor other events are held up (ADR-108 item 7).
//!
//! Every set of the links, a tick's, an event's, a node's off or on, is the link plan at the run's
//! time it is made, and none goes back to an earlier time (ADR-124): an event done on time sets the
//! links of its own time; one done late, those where the nodes are then, with every event due by
//! then. So events due together take effect together: the first done sets the links they all
//! change, and logs how many; the others log only what changed since, often none.
//!
//! Each event done, and each jammer's end, is a row of the run's `events.csv` ([`EventLog`],
//! ADR-111), and is logged as its row says: its time in the scenario and how late it started; a
//! power event also how long it took and when its node went off and came on the air. An event that
//! fails ends the play, as a failed link update or a row that cannot be written does.
//!
//! Each event runs in a span of its own (`event`, `jam_end`) with its kind and what it acts on, and
//! each step of a node's turn in one inside it (`step`), the work that runs while the play goes on
//! too, so what a port logs names them. The ticks have none.

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::time::Duration;
use std::{future, iter};

use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use skein_common::identity::NodeId;
use skein_common::radio::Band;
use skein_sim_model::scenario::{
    Action, EudChange, EudLink, Event, JamLength, PowerChange, Timeline,
};
use thiserror::Error;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{Instrument as _, Span, debug, field, info, info_span};

use super::air::{LinkUpdates, UPDATE_PERIOD, directions};
use super::clock::since;
use super::plan::{EudVeth, Netns, NodeBed, Radio, VethEnd};
use super::ports::{
    Air, ContainerPower, LinkEvents, MediumError, Misplaced, NetnsFd, NotHeld, Placed, PortError,
    PortSet, Prepared, Radar, RadioPower, Radios,
};
use super::recorder::RecorderError;
use crate::output::OutputError;

pub use self::log::EventLogError;
use self::log::{Detail, EventRow};
pub(crate) use self::log::{EventLog, read};

mod log;

/// What the events act on besides the medium, of the port set `P`: the radios, the EUD links, the
/// radar, the containers, and the testbed's nodes with the run's events placed on them.
#[derive(Debug)]
pub(crate) struct Targets<'a, P: PortSet> {
    /// The radios.
    pub(crate) radios: &'a P::Radios,
    /// The EUD links and the nodes' namespaces.
    pub(crate) links: &'a P::Links,
    /// The radios' radar.
    pub(crate) radar: &'a mut P::Radar,
    /// The containers.
    pub(crate) containers: &'a P::Containers,
    /// The testbed's nodes, and the run's events on them.
    pub(crate) nodes: &'a UpNodes<Prepared<P>>,
}

/// A node of a testbed that is up, as the play acts on it: its part of the plan, its namespace,
/// its EUD's, which it has if it has an EUD and only then, and its container `C`, prepared. Only
/// [`UpNode::new`] makes one, from parts that agree.
#[derive(Debug)]
pub(crate) struct UpNode<C> {
    bed: NodeBed,
    own: NetnsFd,
    eud: Option<NetnsFd>,
    container: C,
}

/// The parts of a node that do not agree, given back by [`UpNode::new`], with what is misplaced.
#[derive(Debug)]
pub(crate) struct Unplaced<C> {
    /// What is misplaced.
    pub(crate) misplaced: Misplaced,
    /// The node's part of the plan.
    pub(crate) bed: NodeBed,
    /// The namespace given as the node's.
    pub(crate) own: NetnsFd,
    /// The namespace given as its EUD's.
    pub(crate) eud: Option<NetnsFd>,
    /// Its container.
    pub(crate) container: C,
}

impl<C> UpNode<C> {
    /// `bed`'s node, in its namespace `own`, its EUD's namespace `eud`, and its container.
    ///
    /// # Errors
    /// [`Unplaced`], with every part given back, if `own` is not the node's namespace, or `eud` is
    /// not its EUD's: another, missing for a node with an EUD, or given for one without.
    pub(crate) fn new(
        bed: NodeBed,
        own: NetnsFd,
        eud: Option<NetnsFd>,
        container: C,
    ) -> Result<Self, Box<Unplaced<C>>> {
        let misplaced = if own.netns() == bed.netns() {
            match (bed.eud_link(), &eud) {
                (Some(link), Some(netns)) => {
                    let end = link.eud_end().netns();
                    (netns.netns() != end).then_some(Misplaced {
                        own: end,
                        given: netns.netns(),
                    })
                }
                // The EUD's end would go in the node's namespace.
                (Some(link), None) => Some(Misplaced {
                    own: link.eud_end().netns(),
                    given: own.netns(),
                }),
                // What goes in the node's namespace would have a second one.
                (None, Some(netns)) => Some(Misplaced {
                    own: bed.netns(),
                    given: netns.netns(),
                }),
                (None, None) => None,
            }
        } else {
            Some(Misplaced {
                own: bed.netns(),
                given: own.netns(),
            })
        };
        match misplaced {
            Some(misplaced) => Err(Box::new(Unplaced {
                misplaced,
                bed,
                own,
                eud,
                container,
            })),
            None => Ok(Self {
                bed,
                own,
                eud,
                container,
            }),
        }
    }

    /// The node.
    #[must_use]
    pub(crate) const fn id(&self) -> NodeId {
        self.bed.id()
    }

    /// Its part of the testbed in its namespace.
    ///
    /// # Errors
    /// [`Misplaced`] if its namespace is not its own, which [`Self::new`] refuses.
    pub(crate) fn placed(&self) -> Result<Placed<'_, &NodeBed>, Misplaced> {
        self.own.place(&self.bed)
    }

    /// Its EUD's end, with the EUD's link `link`, in the EUD's namespace.
    ///
    /// # Errors
    /// [`Misplaced`] if that namespace is not the EUD's, or the node has none, which places the end
    /// in the node's own; [`Self::new`] refuses both.
    pub(crate) fn eud_end(&self, link: EudLink) -> Result<Placed<'_, VethEnd>, Misplaced> {
        let end = EudVeth::new(self.id(), link).eud_end();
        self.eud.as_ref().unwrap_or(&self.own).place(end)
    }

    /// Its container.
    #[must_use]
    pub(crate) const fn container(&self) -> &C {
        &self.container
    }

    /// Its part of the plan, its namespace, its EUD's, and its container, for its removal.
    #[must_use]
    pub(crate) fn into_parts(self) -> (NodeBed, NetnsFd, Option<NetnsFd>, C) {
        (self.bed, self.own, self.eud, self.container)
    }
}

/// The nodes of a testbed that is up, in the plan's order, and the run's events placed on them:
/// each cue names its node by its place among these nodes ([`Slot`]). Only [`Self::place`] makes
/// one, the cues with the nodes they were placed on, so a cue never meets other nodes.
#[derive(Debug)]
pub(crate) struct UpNodes<C> {
    nodes: Vec<UpNode<C>>,
    /// The run's events and jammers' ends, in time order.
    cues: Vec<Cue>,
}

/// A node's place among the [`UpNodes`] its cue was placed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Slot(usize);

impl<C> UpNodes<C> {
    /// `nodes`, in the plan's order, with the events of `timeline` placed on them, in time order:
    /// at one time, the jammers that end, then the events in the timeline's order.
    ///
    /// # Errors
    /// [`NotHeld`] with the namespace of the first event whose node, or whose node's
    /// EUD, is not among `nodes`, and `nodes` back. A scenario's events name only its nodes, and
    /// an EUD event only a node with an EUD (skein-sim-model's checks), so a plan's never do.
    pub(crate) fn place(
        nodes: Vec<UpNode<C>>,
        timeline: &Timeline,
    ) -> Result<Self, (NotHeld, Vec<UpNode<C>>)> {
        match cues(&nodes, timeline) {
            Ok(cues) => Ok(Self { nodes, cues }),
            Err(unheld) => Err((unheld, nodes)),
        }
    }

    /// The node at `slot`, which a cue of these nodes names: one of them, which never shrink.
    fn get(&self, slot: Slot) -> &UpNode<C> {
        &self.nodes[slot.0]
    }

    /// Every node's namespaces: its own, then its EUD's.
    pub(crate) fn namespaces(&self) -> impl Iterator<Item = &NetnsFd> {
        self.nodes
            .iter()
            .flat_map(|up| iter::once(&up.own).chain(&up.eud))
    }

    /// The nodes, for their removal.
    #[must_use]
    pub(crate) fn into_nodes(self) -> Vec<UpNode<C>> {
        self.nodes
    }
}

/// The cues of `timeline` on `nodes`, in time order: at one time, the jammers that end, then the
/// events in the timeline's order ([`UpNodes::place`]).
fn cues<C>(nodes: &[UpNode<C>], timeline: &Timeline) -> Result<Vec<Cue>, NotHeld> {
    let find = |node: NodeId, netns: Netns| {
        nodes
            .iter()
            .enumerate()
            .find(|(_, up)| up.id() == node)
            .map(|(at, up)| (Slot(at), up))
            .ok_or(NotHeld(netns))
    };
    let ends = timeline.iter().filter_map(|event| match event.action {
        Action::Jam {
            node,
            band,
            length: JamLength::For(length),
            ..
        } => Some(Cue::JamEnds {
            at: event.at.saturating_add(length.get()),
            node,
            band,
        }),
        Action::Jam {
            length: JamLength::UntilTheEnd,
            ..
        }
        | Action::Power { .. }
        | Action::Radar { .. }
        | Action::Uplink { .. }
        | Action::Eud { .. }
        | Action::Link { .. } => None,
    });
    let mut cues: Vec<Cue> = ends.collect();
    for &event in timeline {
        cues.push(match event.action {
            Action::Power { node, change } => {
                let (at, _) = find(node, Netns::Node(node))?;
                Cue::Turn(at, event, power_steps(change))
            }
            Action::Radar { node } => {
                let (at, _) = find(node, Netns::Node(node))?;
                Cue::Turn(at, event, &[Step::Radar])
            }
            Action::Eud { node, change } => {
                let netns = Netns::Eud(node);
                let (at, up) = find(node, netns)?;
                if up.eud.is_none() {
                    return Err(NotHeld(netns));
                }
                let link = match change {
                    EudChange::Attach => EudLink::Attached,
                    EudChange::Detach => EudLink::Detached,
                };
                Cue::Eud(at, event, link)
            }
            Action::Link { .. } | Action::Jam { .. } => Cue::Medium(event),
            Action::Uplink { .. } => Cue::Uplink(event),
        });
    }
    // A stable sort: the ends first at a time, then the events in the timeline's order.
    cues.sort_by_key(|cue| (cue.at(), !matches!(cue, Cue::JamEnds { .. })));
    Ok(cues)
}

/// A step of an event that takes its turn on its node (ADR-108).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Off the air: its links cut and its EUD port down, at once.
    Off,
    /// Its interfaces out of their masters, its radios destroyed and its namespace cleared to what
    /// the setup made in it: the kernel's work, which takes a while, so it runs while the play goes
    /// on. Measured in the VM test `sim-power`: 94–117 ms for a node's radios, `bat0` and `br0`
    /// (2026-12-26, #540), against 2.70–2.75 s with the radios released while still in `bat0`
    /// (2026-12-25, #539).
    Clear,
    /// Its radios made and moved into its namespace, as the setup did, while the play goes on.
    Build,
    /// On the air: its links set again.
    On,
    /// A job of its container, which takes a while, so it runs while the play goes on.
    Job(Job),
    /// A radar pulse on its `mesh5` radio.
    Radar,
}

impl Step {
    /// Stable, low-cardinality label for logs and metrics: what the step does.
    const fn kind(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Clear => "clear",
            Self::Build => "build",
            Self::On => "on",
            Self::Job(Job::ShutDown) => "shut-down",
            Self::Job(Job::Crash) => "crash",
            Self::Job(Job::Boot) => "boot",
            Self::Radar => "radar",
        }
    }

    /// The span it runs in, in its event's `event`.
    fn span(self, event: &Span) -> Span {
        info_span!(parent: event, "step", kind = %self.kind())
    }
}

/// A job of a node's container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    /// Its system's own shutdown.
    ShutDown,
    /// Every process killed.
    Crash,
    /// A boot.
    Boot,
}

/// A step of a node's turn that takes a while, with what it acts on: it runs while the play goes
/// on, so it holds up neither the ticks nor other events (ADR-108 item 7).
#[derive(Debug)]
enum Work<'a, P> {
    /// A job of its container.
    Job(Job, &'a P),
    /// Its clear ([`Step::Clear`]): its part of the testbed, in its namespace.
    Clear(Placed<'a, &'a NodeBed>),
    /// Its build ([`Step::Build`]): its part of the testbed, in its namespace.
    Build(Placed<'a, &'a NodeBed>),
}

/// The steps of a power event (ADR-108).
const fn power_steps(change: PowerChange) -> &'static [Step] {
    match change {
        PowerChange::Crash => &[Step::Off, Step::Job(Job::Crash), Step::Clear],
        PowerChange::Down => &[Step::Job(Job::ShutDown), Step::Off, Step::Clear],
        PowerChange::Up => &[Step::Build, Step::Job(Job::Boot), Step::On],
        PowerChange::Reboot => &[
            Step::Job(Job::ShutDown),
            Step::Off,
            Step::Clear,
            Step::Build,
            Step::Job(Job::Boot),
            Step::On,
        ],
    }
}

/// A time of the run at which the testbed acts, with what it acts on, decided where the event was
/// placed ([`UpNodes::place`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cue {
    /// A link event or a jammer: it acts on the medium.
    Medium(Event),
    /// A gateway's uplink: a placeholder until S6.01 gives the gateways a WAN.
    Uplink(Event),
    /// A power event or a radar, with its steps, which takes its turn on the node at the slot.
    Turn(Slot, Event, &'static [Step]),
    /// An EUD plugged in or out, to the link it then has, of the node at the slot, which has one.
    Eud(Slot, Event, EudLink),
    /// A jammer's end.
    JamEnds {
        at: Duration,
        node: NodeId,
        band: Band,
    },
}

impl Cue {
    const fn at(&self) -> Duration {
        match self {
            Self::Medium(event)
            | Self::Uplink(event)
            | Self::Turn(_, event, _)
            | Self::Eud(_, event, _) => event.at,
            Self::JamEnds { at, .. } => *at,
        }
    }
}

/// The span an event runs in: its kind, its time, and the node or the link it acts on.
fn event_span(event: Event) -> Span {
    let kind = event.action.kind();
    let t_s = event.at.as_secs_f64();
    match event.action {
        Action::Power { node, .. }
        | Action::Radar { node }
        | Action::Uplink { node, .. }
        | Action::Eud { node, .. }
        | Action::Jam { node, .. } => info_span!("event", %kind, t_s, %node),
        Action::Link { link, .. } => info_span!("event", %kind, t_s, %link),
    }
}

/// Plays the cues of `targets` from `start`, the run's t = 0: every [`UPDATE_PERIOD`] the links'
/// changes, and each event at its time, or at its node's turn. A tick missed while the loop was
/// busy is skipped, not made up; an event that comes late is done at once, with the links of the
/// time it is done. Each event done, and each jammer's end, is a row of `log`. Returns only when an
/// update, an event or a row fails.
///
/// # Errors
/// [`PlayError`]: the first link update, event or row that fails.
pub(crate) async fn play<A: Air + Send, P: PortSet>(
    air: &mut A,
    links: &mut LinkUpdates,
    targets: Targets<'_, P>,
    log: &mut EventLog,
    start: Instant,
) -> Result<Infallible, PlayError> {
    let Targets {
        radios,
        links: eud_links,
        radar,
        containers,
        nodes,
    } = targets;
    let mut stage: Stage<'_, A, P> = Stage {
        air,
        links,
        eud_links,
        radar,
        nodes,
        log,
        start,
        waiting: BTreeMap::new(),
        underway: BTreeMap::new(),
    };
    let mut jobs = FuturesUnordered::new();
    let mut cues = nodes.cues.iter().copied().peekable();
    // The first tick one period after t = 0, whose links were set before the containers booted.
    let first = start.checked_add(UPDATE_PERIOD).unwrap_or(start);
    let mut ticks = tokio::time::interval_at(first, UPDATE_PERIOD);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        let due = cues.peek().map(|cue| start.checked_add(cue.at()));
        let next_cue = async {
            match due {
                Some(Some(at)) => tokio::time::sleep_until(at).await,
                // No cue left, or one beyond any instant.
                Some(None) | None => future::pending().await,
            }
        };
        let next = tokio::select! {
            // A job's end, then a cue, then a tick: what happened first is done first, and a tick
            // finds the links of a cue due with it set.
            biased;
            Some((slot, done)) = jobs.next(), if !jobs.is_empty() => stage.job_done(slot, done).await?,
            () = next_cue => match cues.next() {
                Some(cue) => stage.cue(cue).await?,
                None => None,
            },
            // The links of the time it runs: a loop held past a tick's deadline still gets that
            // deadline, behind the sets made since (ADR-124).
            _ = ticks.tick() => {
                let changes = stage.links.changes_at(stage.now());
                if !changes.is_empty() {
                    debug!(changes = changes.len(), "links follow the nodes");
                    stage.air.set(&changes).await.map_err(PlayError::Links)?;
                }
                None
            }
        };
        if let Some(Started {
            slot,
            event,
            work,
            span,
        }) = next
        {
            jobs.push(run(containers, radios, eud_links, slot, event, work).instrument(span));
        }
    }
}

/// `work` of `event` on the node at `slot`, with the slot it is for: its failure is the event's.
async fn run<R: RadioPower, L: LinkEvents, C: ContainerPower>(
    containers: &C,
    radios: &R,
    links: &L,
    slot: Slot,
    event: Event,
    work: Work<'_, C::Prepared>,
) -> (Slot, Result<(), PlayError>) {
    let done = match work {
        Work::Job(job, container) => {
            let done = match job {
                Job::ShutDown => containers.shut_down(container).await,
                Job::Crash => containers.crash(container).await,
                Job::Boot => containers.boot(container).await,
            };
            done.map_err(PortError::from)
        }
        Work::Clear(bed) => clear(radios, links, bed).await,
        Work::Build(bed) => build(radios, bed).await,
    };
    (slot, done.map_err(event_failed(event)))
}

/// Clears `bed`'s node: its interfaces out of their masters, then its radios destroyed, then its
/// namespace cleared to what the setup made in it, its EUD port left down. The radios go once their
/// interfaces are out of `bat0`, so batman-adv holds no reference to them that their release would
/// wait for (#540, [`LinkEvents::detach_node`]).
async fn clear<R: RadioPower, L: LinkEvents>(
    radios: &R,
    links: &L,
    bed: Placed<'_, &NodeBed>,
) -> Result<(), PortError> {
    links.detach_node(bed.netns()).await?;
    radios.destroy(bed.get().id()).await?;
    links.clear_node(bed).await?;
    Ok(())
}

/// Makes `bed`'s radios and moves them into its namespace, as the setup did. Their `card_max` is
/// not read again: the regdb does not change during a run.
async fn build<R: Radios>(radios: &R, bed: Placed<'_, &NodeBed>) -> Result<(), PortError> {
    for radio in bed.get().radios() {
        let created = radios.create(radio).await?;
        radios.move_to(bed.netns().place(created)?).await?;
    }
    Ok(())
}

/// The work a node's turn waits for: the node's slot, the event it is for, the work, and the span
/// it runs in, its step's in its event's.
struct Started<'a, C> {
    slot: Slot,
    event: Event,
    work: Work<'a, C>,
    span: Span,
}

/// What a play acts on, and the events that take their turns on the nodes.
struct Stage<'a, A, P: PortSet> {
    air: &'a mut A,
    links: &'a mut LinkUpdates,
    eud_links: &'a P::Links,
    radar: &'a mut P::Radar,
    nodes: &'a UpNodes<Prepared<P>>,
    log: &'a mut EventLog,
    start: Instant,
    /// The events waiting for their node's turn, with their steps, in the order they came, by the
    /// node's slot.
    waiting: BTreeMap<Slot, VecDeque<(Event, &'static [Step])>>,
    /// The event under way on each node that has one, by the node's slot.
    underway: BTreeMap<Slot, Underway>,
}

/// A node's event under way.
#[derive(Debug)]
struct Underway {
    event: Event,
    /// Its steps not done yet.
    steps: &'static [Step],
    /// The run's time it started at.
    began: Duration,
    /// When it took the node off the air, and on, if it did.
    off: Option<Duration>,
    on: Option<Duration>,
    /// The span it runs in, from its start to its end.
    span: Span,
}

/// What a cue starts: the work of a node's turn, if it does.
type Cued<'a, P> = Result<Option<Started<'a, Prepared<P>>>, PlayError>;

impl<'a, A: Air + Send, P: PortSet> Stage<'a, A, P> {
    /// The run's time now.
    fn now(&self) -> Duration {
        since(self.start)
    }

    /// Does `cue`; returns the work it started, if it did.
    async fn cue(&mut self, cue: Cue) -> Cued<'a, P> {
        // The time it is done at: late, the links of its own time would take the moving nodes
        // back, and undo what a tick or an event set since (ADR-124).
        let now = self.now();
        match cue {
            Cue::JamEnds { at, node, band } => {
                let span = info_span!("jam_end", %node, %band);
                self.jam_ends(at, node, band, now).instrument(span).await?;
            }
            Cue::Turn(slot, event, steps) => {
                self.waiting
                    .entry(slot)
                    .or_default()
                    .push_back((event, steps));
                if self.underway.contains_key(&slot) {
                    return Ok(None);
                }
                return self.advance(slot).await;
            }
            Cue::Eud(slot, event, link) => {
                self.eud(slot, event, link, now)
                    .instrument(event_span(event))
                    .await?;
            }
            Cue::Medium(event) => {
                self.medium(event, now)
                    .instrument(event_span(event))
                    .await?;
            }
            Cue::Uplink(event) => {
                let late = now.saturating_sub(event.at);
                event_span(event)
                    .in_scope(|| self.record(event_done(event, late, Detail::Placeholder)))?;
            }
        }
        Ok(None)
    }

    /// Does the EUD event `event` of the node at `slot` at the run's time `now`: the EUD's end up
    /// or down, as `link` says.
    async fn eud(
        &mut self,
        slot: Slot,
        event: Event,
        link: EudLink,
        now: Duration,
    ) -> Result<(), PlayError> {
        let end = self
            .nodes
            .get(slot)
            .eud_end(link)
            .map_err(event_failed(event))?;
        self.eud_links
            .set_state(end)
            .await
            .map_err(event_failed(event))?;
        self.record(event_done(
            event,
            now.saturating_sub(event.at),
            Detail::Plain,
        ))
    }

    /// Ends the jammer on `node`'s `band` that ends at `at`, at the run's time `now`.
    async fn jam_ends(
        &mut self,
        at: Duration,
        node: NodeId,
        band: Band,
        now: Duration,
    ) -> Result<(), PlayError> {
        let late = now.saturating_sub(at);
        let links = self.set_links_at(now).await.map_err(PlayError::Links)?;
        self.record(jammer_ended(at, node, band, late, links))
    }

    /// Does `event`, a link event or a jammer, at the run's time `now`: the links it changes set.
    async fn medium(&mut self, event: Event, now: Duration) -> Result<(), PlayError> {
        let links = self.set_links_at(now).await.map_err(event_failed(event))?;
        self.record(event_done(
            event,
            now.saturating_sub(event.at),
            Detail::Medium { links },
        ))
    }

    /// Writes `row` into the run's `events.csv`, out before the play goes on.
    fn record(&mut self, row: EventRow) -> Result<(), PlayError> {
        self.log.record(row).map_err(PlayError::EventLog)
    }

    /// The end of the work of the node at `slot`: its turn goes on, or the work's failure, its
    /// event's, ends the play.
    async fn job_done(&mut self, slot: Slot, done: Result<(), PlayError>) -> Cued<'a, P> {
        done?;
        self.advance(slot).await
    }

    /// Takes the turn of the node at `slot` as far as it goes without waiting: the steps of its
    /// event under way, or of the next one waiting, up to the next that takes a while, whose work
    /// it returns. The quick ones are done here, at their moment: off and on are the moments the
    /// log gives (ADR-108 item 8), and they set the links the ticks set.
    async fn advance(&mut self, slot: Slot) -> Cued<'a, P> {
        let nodes = self.nodes;
        let up = nodes.get(slot);
        let node = up.id();
        loop {
            let Some(mut underway) = self.underway.remove(&slot) else {
                let Some((event, steps)) =
                    self.waiting.get_mut(&slot).and_then(VecDeque::pop_front)
                else {
                    return Ok(None);
                };
                let began = self.now();
                let underway = Underway {
                    event,
                    steps,
                    began,
                    off: None,
                    on: None,
                    span: event_span(event),
                };
                self.underway.insert(slot, underway);
                continue;
            };
            let Some((&step, rest)) = underway.steps.split_first() else {
                underway.span.in_scope(|| self.log_done(&underway))?;
                continue;
            };
            underway.steps = rest;
            let event = underway.event;
            let in_step = step.span(&underway.span);
            let work = match step {
                Step::Off => {
                    underway.off = Some(self.off(up, event).instrument(in_step.clone()).await?);
                    None
                }
                Step::Clear => Some(Work::Clear(up.placed().map_err(event_failed(event))?)),
                Step::Build => Some(Work::Build(up.placed().map_err(event_failed(event))?)),
                Step::On => {
                    let on = self.on(node).instrument(in_step.clone()).await;
                    underway.on = Some(on.map_err(event_failed(event))?);
                    None
                }
                Step::Job(job) => Some(Work::Job(job, up.container())),
                Step::Radar => {
                    let radio = Radio::new(node, Band::Mesh5);
                    let pulsed = self
                        .radar
                        .simulate_radar(radio)
                        .instrument(in_step.clone())
                        .await;
                    pulsed.map_err(event_failed(event))?;
                    None
                }
            };
            self.underway.insert(slot, underway);
            if let Some(work) = work {
                return Ok(Some(Started {
                    slot,
                    event,
                    work,
                    span: in_step,
                }));
            }
        }
    }

    /// Takes `up`'s node off the air for `event`: its links cut and its EUD port down, so its EUD
    /// loses its carrier. Returns the run's time of the cut.
    async fn off(&mut self, up: &UpNode<Prepared<P>>, event: Event) -> Result<Duration, PlayError> {
        let bed = up.placed().map_err(event_failed(event))?;
        let at = self.now();
        self.links.power_off(up.id());
        self.set_links_at(at).await.map_err(event_failed(event))?;
        if let Some(port) = bed.eud_port() {
            let set = self.eud_links.set_state(port).await;
            set.map_err(event_failed(event))?;
        }
        Ok(at)
    }

    /// Puts `node` on the air: its links set again. Returns the run's time of the links.
    async fn on(&mut self, node: NodeId) -> Result<Duration, MediumError> {
        let at = self.now();
        self.links.power_on(node);
        self.set_links_at(at).await?;
        Ok(at)
    }

    /// Logs an event that took its turn, once done, and writes its row.
    fn log_done(&mut self, underway: &Underway) -> Result<(), PlayError> {
        let event = underway.event;
        let detail = match event.action {
            Action::Radar { .. } => Detail::Plain,
            Action::Power { .. }
            | Action::Uplink { .. }
            | Action::Eud { .. }
            | Action::Link { .. }
            | Action::Jam { .. } => Detail::Power {
                took: self.now().saturating_sub(underway.began),
                off: underway.off,
                on: underway.on,
            },
        };
        let late = underway.began.saturating_sub(event.at);
        self.record(event_done(event, late, detail))
    }

    /// Sets the links that changed by `now`, the run's time the set is made at (ADR-124); returns
    /// how many directions it set: their SNR, their gray flag or both.
    async fn set_links_at(&mut self, now: Duration) -> Result<usize, MediumError> {
        let changes = self.links.changes_at(now);
        if !changes.is_empty() {
            self.air.set(&changes).await?;
        }
        Ok(directions(&changes))
    }
}

/// The failure of `event` that its source gives, for `map_err`: what a port of the testbed could
/// not do for it.
fn event_failed<E: Into<PortError>>(event: Event) -> impl FnOnce(E) -> PlayError {
    move |source| PlayError::Event {
        event,
        source: source.into(),
    }
}

/// The row of `event` done, late by `late`, with `detail`, logged as its journal line
/// ([`journal`]).
fn event_done(event: Event, late: Duration, detail: Detail) -> EventRow {
    let row = EventRow::of(event.action, event.at, late, detail);
    journal(&row, Some(event.action));
    row
}

/// The row of the end of `node`'s jammer on `band`, due at `at`, late by `late`, which set `links`
/// link directions, logged as its journal line ([`journal`]).
fn jammer_ended(at: Duration, node: NodeId, band: Band, late: Duration, links: usize) -> EventRow {
    let row = EventRow::jam_end(at, node, band, late, links);
    journal(&row, None);
    row
}

/// Logs `row` as its journal line: what the row says (ADR-107 item 7, ADR-111 item 8), with
/// `event`, the event as the scenario says it; a jammer's end names its node and band instead, and
/// a radar its radio. Only through [`event_done`] and [`jammer_ended`], which build the row they
/// pass, so an event's row always comes with its event and a jammer's end's without.
fn journal(row: &EventRow, event: Option<Action>) {
    let t_s = row.at.as_secs_f64();
    let late_ms = row.late.as_millis();
    let kind = field::display(row.kind);
    let event = event.map(field::display);
    match row.detail {
        Detail::Plain => {
            let radio = row.node.zip(row.band);
            let radio = radio.map(|(node, band)| field::display(Radio::new(node, band)));
            info!(t_s, late_ms, kind, event, radio, "event");
        }
        Detail::Medium { links } => info!(t_s, late_ms, kind, event, links, "event"),
        Detail::JamEnd { links } => {
            let (node, band) = (row.node.map(field::display), row.band.map(field::display));
            info!(t_s, late_ms, kind, node, band, links, "jammer ends");
        }
        Detail::Placeholder => info!(
            t_s,
            late_ms,
            kind,
            event,
            placeholder = "the gateways have no WAN until S6.01",
            "event"
        ),
        Detail::Power { took, off, on } => {
            let took_ms = took.as_millis();
            let off_s = off.map(|off| off.as_secs_f64());
            let on_s = on.map(|on| on.as_secs_f64());
            info!(t_s, late_ms, took_ms, off_s, on_s, kind, event, "event");
        }
    }
}

/// Why the play stopped.
#[derive(Debug, Error)]
pub enum PlayError {
    /// A link update failed: the medium no longer follows the nodes.
    #[error("the links could not follow the nodes")]
    Links(#[source] MediumError),
    /// An event failed.
    #[error("{event}")]
    Event {
        /// The event.
        event: Event,
        /// Why.
        #[source]
        source: PortError,
    },
    /// The run's traffic failed (ADR-110).
    #[error("the run's traffic")]
    Traffic(#[from] RecorderError<super::traffic::TrafficError>),
    /// The run's metrics failed (ADR-111).
    #[error("the run's metrics")]
    Metrics(#[from] RecorderError<super::metrics::MetricsError>),
    /// The run's memory failed (ADR-223).
    #[error("the run's memory")]
    Memory(#[from] RecorderError<super::memory::MemoryError>),
    /// The run's airtime failed (ADR-112).
    #[error("the run's airtime")]
    Airtime(#[from] RecorderError<super::airtime::AirtimeError>),
    /// The run's events could not be written (ADR-111).
    #[error("the run's events")]
    EventLog(#[source] EventLogError),
    /// The run's t = 0 could not be recorded in its `run.toml` (ADR-110).
    #[error("recording the run's start")]
    Start(#[source] OutputError),
}

impl PlayError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Links(_) => "links-failed",
            Self::Event { .. } => "event-failed",
            Self::Traffic(_) => "traffic-failed",
            Self::Metrics(_) => "metrics-failed",
            Self::Memory(_) => "memory-failed",
            Self::Airtime(_) => "airtime-failed",
            Self::EventLog(_) => "event-log-failed",
            Self::Start(_) => "start-record-failed",
        }
    }
}

#[cfg(test)]
mod tests;
