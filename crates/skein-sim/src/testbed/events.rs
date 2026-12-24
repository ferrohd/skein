// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's events on the testbed (08 §2.4, ADR-092, ADR-107, ADR-108). [`play`] keeps the links
//! in wmediumd following the nodes every [`UPDATE_PERIOD`] (ADR-105) and does each event at its
//! time from the run's t = 0:
//! - **link events and jammers:** the links they change are set at once, at the event's time, not
//!   at the next tick; a jammer's end is a cue of its own. What they do is part of the link plan
//!   (`Impairments`), so events at t = 0 are already in the links set before the boot;
//! - **`eud_attach`, `eud_detach`:** the EUD's end of its link up or down, so the node's EUD port
//!   gets or loses its carrier, as when the EUD was plugged in at the start;
//! - **a node's power** ([`Step`], ADR-108): off, the node leaves the air (its links cut, its EUD
//!   port down), then its radios are destroyed and its namespace is cleared to what the setup made
//!   in it; on, its radios are made again, its container boots, and then its links come back. Not
//!   before: until its interfaces exist, a peer that still counts it as one would get wmediumd's
//!   acknowledgements, which follow the link alone, for frames nobody receives;
//!   - **`crash`:** off at once, then every process of its container killed, then cleared;
//!   - **`node_down`:** its container shut down, then off and cleared;
//!   - **`node_up`:** its radios, its boot, then on the air;
//!   - **`reboot`:** `node_down`, then `node_up`;
//! - **`radar`:** a radar pulse on the node's `mesh5` radio;
//! - **uplink events:** logged; they are placeholders until S6.01 gives the gateways a WAN.
//!
//! A node's power events and its radar take their turn on the node: each starts once the one
//! before is done, as a node boots before its radio detects anything. The steps that take a while,
//! its container's jobs (a shutdown, a crash, a boot) and its clear and build, run while the play
//! goes on, so neither the ticks nor other events are held up (ADR-108 item 7).
//!
//! Each event is logged once done, with the run's time and how late it started; a power event also
//! with how long it took and when its node went off and came on the air. What link events do is a
//! function of the time, so link events at one time take effect together: the first of them sets
//! the links they all change, and logs how many. The same goes into the run's `events.csv`, a row
//! per event and per jammer's end ([`EventLog`], ADR-111). An event that fails ends the play, as a
//! failed link update or a row that cannot be written does.

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::future;
use std::time::Duration;

use futures::StreamExt as _;
use futures::stream::FuturesUnordered;
use skein_common::identity::NodeId;
use skein_common::regulatory::Band;
use skein_sim_model::scenario::{
    Action, EudChange, EudLink, Event, EventKind, JamLength, PowerChange, Timeline,
};
use thiserror::Error;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{debug, info};

use super::air::{LinkUpdates, UPDATE_PERIOD};
use super::netns::NetnsFd;
use super::plan::{EudVeth, Netns, NodeBed, Radio};
use super::ports::{Air, Containers, Links, PortError, Radar, Radios};

pub(crate) use self::log::EventLog;
pub use self::log::EventLogError;
use self::log::{EventRow, Note};

mod log;

/// What the events act on besides the medium: the radios, the EUD links, the radar, the
/// containers, and the testbed's namespaces and nodes.
#[derive(Debug)]
pub(crate) struct Targets<'a, R, L, D, C: Containers> {
    /// The radios.
    pub(crate) radios: &'a R,
    /// The EUD links and the nodes' namespaces.
    pub(crate) links: &'a L,
    /// The radios' radar.
    pub(crate) radar: &'a mut D,
    /// The containers.
    pub(crate) containers: &'a C,
    /// Each node's prepared container.
    pub(crate) prepared: &'a [(NodeId, C::Prepared)],
    /// The testbed's namespaces.
    pub(crate) namespaces: &'a [NetnsFd],
    /// The nodes, in ID order.
    pub(crate) nodes: &'a [NodeBed],
}

/// A step of an event that takes its turn on its node (ADR-108).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Off the air: its links cut and its EUD port down, at once.
    Off,
    /// Its radios destroyed and its namespace cleared to what the setup made in it, which takes a
    /// while (measured in the VM test `sim-power`: about 2.5 s for a node's radios, `bat0` and
    /// `br0`, 2026-12-22), so it runs while the play goes on.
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
    /// Its clear ([`Step::Clear`]): its part of the testbed, and its namespace.
    Clear(&'a NodeBed, &'a NetnsFd),
    /// Its build ([`Step::Build`]): its part of the testbed, and its namespace.
    Build(&'a NodeBed, &'a NetnsFd),
}

/// The node an event takes its turn on, and its steps; `None` for an event that takes no turn.
const fn turn(action: Action) -> Option<(NodeId, &'static [Step])> {
    match action {
        Action::Power { node, change } => Some((
            node,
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
            },
        )),
        Action::Radar { node } => Some((node, &[Step::Radar])),
        Action::Uplink { .. } | Action::Eud { .. } | Action::Link { .. } | Action::Jam { .. } => {
            None
        }
    }
}

/// A time of the run at which the testbed acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cue {
    /// A scenario event.
    Event(Event),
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
            Self::Event(event) => event.at,
            Self::JamEnds { at, .. } => *at,
        }
    }
}

/// The cues of `timeline` in time order: at one time, the jammers that end, then the events in
/// the timeline's order.
fn cues(timeline: &Timeline) -> Vec<Cue> {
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
    let mut cues: Vec<Cue> = ends
        .chain(timeline.iter().copied().map(Cue::Event))
        .collect();
    // A stable sort: the ends first at a time, then the events in the timeline's order.
    cues.sort_by_key(|cue| (cue.at(), matches!(cue, Cue::Event(_))));
    cues
}

/// Plays `timeline` from `start`, the run's t = 0: every [`UPDATE_PERIOD`] the links' changes,
/// and each event at its time, or at its node's turn. A tick missed while the loop was busy is
/// skipped, not made up; an event that comes late is done at once. Each event done, and each
/// jammer's end, is a row of `log`. Returns only when an update, an event or a row fails.
///
/// # Errors
/// [`PlayError`]: the first link update, event or row that fails.
pub(crate) async fn play<A, R, L, D, C>(
    air: &mut A,
    links: &mut LinkUpdates,
    timeline: &Timeline,
    targets: Targets<'_, R, L, D, C>,
    log: &mut EventLog,
    start: Instant,
) -> Result<Infallible, PlayError>
where
    A: Air + Send,
    R: Radios + Sync,
    L: Links + Sync,
    D: Radar + Send,
    C: Containers + Sync,
{
    let Targets {
        radios,
        links: eud_links,
        radar,
        containers,
        prepared,
        namespaces,
        nodes,
    } = targets;
    let mut stage = Stage {
        air,
        links,
        eud_links,
        radar,
        prepared,
        namespaces,
        nodes,
        log,
        start,
        waiting: BTreeMap::new(),
        underway: BTreeMap::new(),
    };
    let mut jobs = FuturesUnordered::new();
    let mut cues = cues(timeline).into_iter().peekable();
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
            Some((node, done)) = jobs.next(), if !jobs.is_empty() => stage.job_done(node, done).await?,
            () = next_cue => match cues.next() {
                Some(cue) => stage.cue(cue).await?,
                None => None,
            },
            now = ticks.tick() => {
                let changes = stage.links.changes_at(now.saturating_duration_since(start));
                if !changes.is_empty() {
                    debug!(changes = changes.len(), "links follow the nodes");
                    stage.air.set(&changes).await.map_err(PlayError::Links)?;
                }
                None
            }
        };
        if let Some((node, work)) = next {
            jobs.push(run(containers, radios, eud_links, node, work));
        }
    }
}

/// `work` of `node`, with the node it is for.
async fn run<R: Radios + Sync, L: Links + Sync, C: Containers + Sync>(
    containers: &C,
    radios: &R,
    links: &L,
    node: NodeId,
    work: Work<'_, C::Prepared>,
) -> (NodeId, Result<(), PortError>) {
    let done = match work {
        Work::Job(job, container) => match job {
            Job::ShutDown => containers.shut_down(container).await,
            Job::Crash => containers.crash(container).await,
            Job::Boot => containers.boot(container).await,
        },
        Work::Clear(bed, netns) => clear(radios, links, bed, netns).await,
        Work::Build(bed, netns) => build(radios, bed, netns).await,
    };
    (node, done)
}

/// Clears `bed`'s node: its radios destroyed, its namespace `netns` cleared to what the setup made
/// in it, its EUD port left down.
async fn clear<R: Radios, L: Links>(
    radios: &R,
    links: &L,
    bed: &NodeBed,
    netns: &NetnsFd,
) -> Result<(), PortError> {
    radios.destroy(bed.id()).await?;
    let eud = bed.eud_link().map(EudVeth::node_end);
    links.clear_node(netns, eud).await
}

/// Makes `bed`'s radios and moves them into its namespace `netns`, as the setup did. Their
/// `card_max` is not read again: the regdb does not change during a run.
async fn build<R: Radios>(radios: &R, bed: &NodeBed, netns: &NetnsFd) -> Result<(), PortError> {
    for radio in bed.radios() {
        let created = radios.create(radio).await?;
        radios.move_to(created, netns).await?;
    }
    Ok(())
}

/// The work a node's turn waits for, with the node.
type Started<'a, P> = Option<(NodeId, Work<'a, P>)>;

/// What a play acts on, and the events that take their turns on the nodes.
struct Stage<'a, A, L, D, P> {
    air: &'a mut A,
    links: &'a mut LinkUpdates,
    eud_links: &'a L,
    radar: &'a mut D,
    /// Each node's prepared container.
    prepared: &'a [(NodeId, P)],
    namespaces: &'a [NetnsFd],
    nodes: &'a [NodeBed],
    log: &'a mut EventLog,
    start: Instant,
    /// The events waiting for their node's turn, in the order they came.
    waiting: BTreeMap<NodeId, VecDeque<Event>>,
    /// The event under way on each node that has one.
    underway: BTreeMap<NodeId, Underway>,
}

/// A node's event under way.
#[derive(Debug, Clone, Copy)]
struct Underway {
    event: Event,
    /// Its steps not done yet.
    steps: &'static [Step],
    /// The run's time it started at.
    began: Duration,
    /// When it took the node off the air, and on, if it did.
    off: Option<Duration>,
    on: Option<Duration>,
}

impl<'a, A, L, D, P> Stage<'a, A, L, D, P>
where
    A: Air + Send,
    L: Links + Sync,
    D: Radar + Send,
{
    /// The run's time now.
    fn now(&self) -> Duration {
        Instant::now().saturating_duration_since(self.start)
    }

    /// Does `cue`; returns the work it started, if it did.
    async fn cue(&mut self, cue: Cue) -> Result<Started<'a, P>, PlayError> {
        let late = self.now().saturating_sub(cue.at());
        let late_ms = late.as_millis();
        let event = match cue {
            Cue::JamEnds { at, node, band } => {
                let links = self.set_links_at(at).await.map_err(PlayError::Links)?;
                let t_s = at.as_secs_f64();
                info!(t_s, late_ms, kind = %EventKind::JamBand, %node, %band, links, "jammer ends");
                let row = EventRow {
                    links: Some(links),
                    note: Some(Note::End),
                    ..EventRow::jam_end(at, node, band, late)
                };
                self.record(row).await?;
                return Ok(None);
            }
            Cue::Event(event) => event,
        };
        if let Some((node, _)) = turn(event.action) {
            self.waiting.entry(node).or_default().push_back(event);
            if self.underway.contains_key(&node) {
                return Ok(None);
            }
            return self.advance(node).await;
        }
        let t_s = event.at.as_secs_f64();
        let kind = event.action.kind();
        let failed = |source| PlayError::Event { event, source };
        let row = EventRow::of(event.action, event.at, late);
        let row = match event.action {
            Action::Link { .. } | Action::Jam { .. } => {
                let links = self.set_links_at(event.at).await.map_err(failed)?;
                info!(t_s, late_ms, %kind, event = %event.action, links, "event");
                EventRow {
                    links: Some(links),
                    ..row
                }
            }
            Action::Eud { node, change } => {
                let link = match change {
                    EudChange::Attach => EudLink::Attached,
                    EudChange::Detach => EudLink::Detached,
                };
                let netns = netns(self.namespaces, Netns::Eud(node), event)?;
                let end = EudVeth::new(node, link).eud_end();
                self.eud_links.set_state(end, netns).await.map_err(failed)?;
                info!(t_s, late_ms, %kind, event = %event.action, "event");
                row
            }
            Action::Uplink { .. } => {
                info!(
                    t_s,
                    late_ms,
                    %kind,
                    event = %event.action,
                    placeholder = "the gateways have no WAN until S6.01",
                    "event"
                );
                EventRow {
                    note: Some(Note::Placeholder),
                    ..row
                }
            }
            // They take their turn on their node.
            Action::Power { .. } | Action::Radar { .. } => return Ok(None),
        };
        self.record(row).await?;
        Ok(None)
    }

    /// Writes `row` into the run's `events.csv`.
    async fn record(&mut self, row: EventRow) -> Result<(), PlayError> {
        self.log.record(row).await.map_err(PlayError::EventLog)
    }

    /// The end of `node`'s work: its turn goes on, or the work's failure ends the play.
    async fn job_done(
        &mut self,
        node: NodeId,
        done: Result<(), PortError>,
    ) -> Result<Started<'a, P>, PlayError> {
        if let Err(source) = done {
            let event = self.underway.get(&node).map(|underway| underway.event);
            return Err(match event {
                Some(event) => PlayError::Event { event, source },
                // Work is only ever started for the event under way.
                None => PlayError::Links(source),
            });
        }
        self.advance(node).await
    }

    /// Takes `node`'s turn as far as it goes without waiting: the steps of its event under way, or
    /// of the next one waiting, up to the next that takes a while, whose work it returns. The
    /// quick ones are done here, at their moment: off and on are the moments the log gives
    /// (ADR-108 item 8), and they set the links the ticks set.
    async fn advance(&mut self, node: NodeId) -> Result<Started<'a, P>, PlayError> {
        loop {
            let Some(mut underway) = self.underway.remove(&node) else {
                let Some(event) = self.waiting.get_mut(&node).and_then(VecDeque::pop_front) else {
                    return Ok(None);
                };
                let steps = turn(event.action).map_or(&[][..], |(_, steps)| steps);
                let began = self.now();
                let underway = Underway {
                    event,
                    steps,
                    began,
                    off: None,
                    on: None,
                };
                self.underway.insert(node, underway);
                continue;
            };
            let Some((&step, rest)) = underway.steps.split_first() else {
                self.log_done(&underway).await?;
                continue;
            };
            underway.steps = rest;
            let event = underway.event;
            let failed = |source| PlayError::Event { event, source };
            let work = match step {
                Step::Off => {
                    underway.off = Some(self.off(node, event).await?);
                    None
                }
                Step::Clear => {
                    let (bed, netns) = bed(self.nodes, self.namespaces, node, event)?;
                    Some(Work::Clear(bed, netns))
                }
                Step::Build => {
                    let (bed, netns) = bed(self.nodes, self.namespaces, node, event)?;
                    Some(Work::Build(bed, netns))
                }
                Step::On => {
                    underway.on = Some(self.on(node).await.map_err(failed)?);
                    None
                }
                Step::Job(job) => Some(Work::Job(job, container(self.prepared, node, event)?)),
                Step::Radar => {
                    let radio = Radio::new(node, Band::Mesh5);
                    self.radar.simulate_radar(radio).await.map_err(failed)?;
                    None
                }
            };
            self.underway.insert(node, underway);
            if let Some(work) = work {
                return Ok(Some((node, work)));
            }
        }
    }

    /// Takes `node` off the air for `event`: its links cut and its EUD port down, so its EUD
    /// loses its carrier. Returns the run's time of the cut.
    async fn off(&mut self, node: NodeId, event: Event) -> Result<Duration, PlayError> {
        let failed = |source| PlayError::Event { event, source };
        let (bed, netns) = bed(self.nodes, self.namespaces, node, event)?;
        let at = self.now();
        self.links.power_off(node);
        self.set_links_at(at).await.map_err(failed)?;
        if let Some(link) = bed.eud_link() {
            self.eud_links
                .set_state(link.node_end(), netns)
                .await
                .map_err(failed)?;
        }
        Ok(at)
    }

    /// Puts `node` on the air: its links set again. Returns the run's time of the links.
    async fn on(&mut self, node: NodeId) -> Result<Duration, PortError> {
        let at = self.now();
        self.links.power_on(node);
        self.set_links_at(at).await?;
        Ok(at)
    }

    /// Logs an event that took its turn, once done, and writes its row.
    async fn log_done(&mut self, underway: &Underway) -> Result<(), PlayError> {
        let event = underway.event;
        let t_s = event.at.as_secs_f64();
        let late = underway.began.saturating_sub(event.at);
        let late_ms = late.as_millis();
        let kind = event.action.kind();
        let row = EventRow::of(event.action, event.at, late);
        let row = match event.action {
            Action::Radar { node } => {
                let radio = Radio::new(node, Band::Mesh5);
                info!(t_s, late_ms, %kind, event = %event.action, %radio, "event");
                row
            }
            Action::Power { .. }
            | Action::Uplink { .. }
            | Action::Eud { .. }
            | Action::Link { .. }
            | Action::Jam { .. } => {
                let took = self.now().saturating_sub(underway.began);
                let took_ms = took.as_millis();
                let off_s = underway.off.map(|off| off.as_secs_f64());
                let on_s = underway.on.map(|on| on.as_secs_f64());
                info!(t_s, late_ms, took_ms, off_s, on_s, %kind, event = %event.action, "event");
                EventRow {
                    took: Some(took),
                    off: underway.off,
                    on: underway.on,
                    ..row
                }
            }
        };
        self.record(row).await
    }

    /// Sets the links that changed by `t`; returns how many directions it set.
    async fn set_links_at(&mut self, t: Duration) -> Result<usize, PortError> {
        let changes = self.links.changes_at(t);
        if !changes.is_empty() {
            self.air.set(&changes).await?;
        }
        Ok(changes.len())
    }
}

/// `node`'s part of the testbed among `nodes`, and its namespace among `namespaces`, which `event`
/// acts on.
fn bed<'a>(
    nodes: &'a [NodeBed],
    namespaces: &'a [NetnsFd],
    node: NodeId,
    event: Event,
) -> Result<(&'a NodeBed, &'a NetnsFd), PlayError> {
    let bed = nodes.iter().find(|bed| bed.id() == node);
    bed.zip(netns(namespaces, Netns::Node(node), event).ok())
        .ok_or(PlayError::NotInTheTestbed(event))
}

/// `node`'s container among `prepared`, which `event` acts on.
fn container<P>(prepared: &[(NodeId, P)], node: NodeId, event: Event) -> Result<&P, PlayError> {
    prepared
        .iter()
        .find_map(|(n, container)| (*n == node).then_some(container))
        .ok_or(PlayError::NotInTheTestbed(event))
}

/// The namespace `netns` among `namespaces`, which `event` acts on.
fn netns(namespaces: &[NetnsFd], netns: Netns, event: Event) -> Result<&NetnsFd, PlayError> {
    namespaces
        .iter()
        .find(|n| n.netns() == netns)
        .ok_or(PlayError::NotInTheTestbed(event))
}

/// Why the play stopped.
#[derive(Debug, Error)]
pub enum PlayError {
    /// A link update failed: the medium no longer follows the nodes.
    #[error("the links could not follow the nodes")]
    Links(#[source] PortError),
    /// An event could not be done.
    #[error("{0}: the testbed has nothing it acts on")]
    NotInTheTestbed(Event),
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
    Traffic(#[from] super::traffic::TrafficError),
    /// The run's metrics failed (ADR-111).
    #[error("the run's metrics")]
    Metrics(#[from] super::metrics::MetricsError),
    /// The run's airtime failed (ADR-112).
    #[error("the run's airtime")]
    Airtime(#[from] super::airtime::AirtimeError),
    /// The run's events could not be written (ADR-111).
    #[error("the run's events")]
    EventLog(#[source] EventLogError),
}

impl PlayError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Links(_) => "links-failed",
            Self::NotInTheTestbed(_) => "event-target-missing",
            Self::Event { .. } => "event-failed",
            Self::Traffic(_) => "traffic-failed",
            Self::Metrics(_) => "metrics-failed",
            Self::Airtime(_) => "airtime-failed",
            Self::EventLog(_) => "event-log-failed",
        }
    }
}

#[cfg(test)]
mod tests;
