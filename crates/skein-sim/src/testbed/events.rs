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
//! Every set of the links, a tick's, an event's, a node's off or on, is the link plan at the run's
//! time it is made, and none goes back to an earlier time (ADR-124): an event done on time sets the
//! links of its own time; one done late, those where the nodes are then, with every event due by
//! then. So events due together take effect together: the first done sets the links they all
//! change, and logs how many; the others log only what changed since, often none.
//!
//! Each event is logged once done, with its time in the scenario and how late it started; a power
//! event also with how long it took and when its node went off and came on the air. The same goes
//! into the run's `events.csv`, a row per event and per jammer's end ([`EventLog`], ADR-111). An
//! event that fails ends the play, as a failed link update or a row that cannot be written does.
//!
//! Each event runs in a span of its own (`event`, `jam_end`) with its kind and what it acts on, and
//! each step of a node's turn in one inside it (`step`), the work that runs while the play goes on
//! too, so what a port logs names them. The ticks have none.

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
use tracing::{Instrument as _, Span, debug, info, info_span};

use super::air::{LinkUpdates, UPDATE_PERIOD};
use super::netns::{NetnsFd, Placed, place_among};
use super::plan::{EudVeth, NodeBed, Radio};
use super::ports::{
    Air, ContainerPower, LinkEvents, PortError, PortSet, Prepared, Radar, RadioPower, Radios,
};

pub use self::log::EventLogError;
use self::log::{Detail, EventRow};
pub(crate) use self::log::{EventLog, read};

mod log;

/// What the events act on besides the medium, of the port set `P`: the radios, the EUD links, the
/// radar, the containers, and the testbed's namespaces and nodes.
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
    /// Each node's prepared container.
    pub(crate) prepared: &'a [(NodeId, Prepared<P>)],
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
    /// while (measured in the VM test `sim-power`: 2.70–2.75 s for a node's radios, `bat0` and
    /// `br0`, 2.66–2.71 s of it the radios' release, which `genl` waits for on a blocking thread,
    /// 2026-12-25, #539), so it runs while the play goes on.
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

impl<P> Work<'_, P> {
    /// PROBE (#539): what it does.
    const fn kind(&self) -> &'static str {
        match self {
            Self::Job(job, _) => Step::Job(*job).kind(),
            Self::Clear(_) => Step::Clear.kind(),
            Self::Build(_) => Step::Build.kind(),
        }
    }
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
/// skipped, not made up; an event that comes late is done at once, with the links of the time it
/// is done. Each event done, and each jammer's end, is a row of `log`. Returns only when an update,
/// an event or a row fails.
///
/// # Errors
/// [`PlayError`]: the first link update, event or row that fails.
pub(crate) async fn play<A: Air + Send, P: PortSet>(
    air: &mut A,
    links: &mut LinkUpdates,
    timeline: &Timeline,
    targets: Targets<'_, P>,
    log: &mut EventLog,
    start: Instant,
) -> Result<Infallible, PlayError> {
    let Targets {
        radios,
        links: eud_links,
        radar,
        containers,
        prepared,
        namespaces,
        nodes,
    } = targets;
    let mut stage: Stage<'_, A, P> = Stage {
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
        measured: Measured::default(),
    };
    super::probe::set_start(start.into_std());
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
            Some((node, done)) = jobs.next(), if !jobs.is_empty() => {
                let began = std::time::Instant::now();
                let next = stage.job_done(node, done).await;
                if began.elapsed() > Duration::from_millis(20) {
                    super::probe::took("loop", &format!("job_done node={node}"), began);
                }
                next?
            }
            () = next_cue => match cues.next() {
                Some(cue) => {
                    let began = std::time::Instant::now();
                    let next = stage.cue(cue).await;
                    if began.elapsed() > Duration::from_millis(20) {
                        super::probe::took("loop", &format!("cue at={:?}", cue.at()), began);
                    }
                    next?
                }
                None => None,
            },
            // The links of the time it runs: a loop held past a tick's deadline still gets that
            // deadline, behind the sets made since (ADR-124).
            deadline = ticks.tick() => {
                let late = Instant::now().saturating_duration_since(deadline);
                if late > Duration::from_millis(100) {
                    info!(
                        deadline_t = super::probe::t_of(deadline.into_std()),
                        t = super::probe::t(),
                        late_ms = late.as_secs_f64() * 1000.0,
                        "probe: late tick"
                    );
                }
                stage.measured.tick(deadline);
                let changes = stage.links.changes_at(stage.now());
                if !changes.is_empty() {
                    debug!(changes = changes.len(), "links follow the nodes");
                    stage.air.set(&changes).await.map_err(PlayError::Links)?;
                }
                None
            }
        };
        if let Some(Started { node, work, span }) = next {
            let label = format!("job {} node={node}", work.kind());
            info!(label, t = super::probe::t(), "probe: job started");
            let job = run(containers, radios, eud_links, node, work);
            jobs.push(super::probe::Probed::new(label, true, job).instrument(span));
        }
    }
}

/// `work` of `node`, with the node it is for.
async fn run<R: RadioPower, L: LinkEvents, C: ContainerPower>(
    containers: &C,
    radios: &R,
    links: &L,
    node: NodeId,
    work: Work<'_, C::Prepared>,
) -> (NodeId, Result<(), PortError>) {
    let label = format!("job {} node={node}", work.kind());
    let began = std::time::Instant::now();
    let done = match work {
        Work::Job(job, container) => match job {
            Job::ShutDown => containers.shut_down(container).await,
            Job::Crash => containers.crash(container).await,
            Job::Boot => containers.boot(container).await,
        },
        Work::Clear(bed) => clear(radios, links, bed).await,
        Work::Build(bed) => build(radios, bed).await,
    };
    super::probe::took(&label, "whole job", began);
    (node, done)
}

/// Clears `bed`'s node: its radios destroyed, its namespace cleared to what the setup made in it,
/// its EUD port left down.
async fn clear<R: RadioPower, L: LinkEvents>(
    radios: &R,
    links: &L,
    bed: Placed<'_, &NodeBed>,
) -> Result<(), PortError> {
    let label = format!("clear node={}", bed.get().id());
    // PROBE (#540): each power-off of sim-power detaches its node's mesh interfaces another way
    // before the release.
    let how = super::probe::Detach::of(bed.get().id().get());
    super::probe::kmsg(&format!("{label} detach {how:?} begins"));
    let began = std::time::Instant::now();
    let detached = links.probe_detach(bed, how).await;
    super::probe::took(&label, &format!("detach {how:?}"), began);
    super::probe::kmsg(&format!("{label} detach {how:?} ends"));
    detached?;
    super::probe::kmsg(&format!("{label} release begins"));
    let began = std::time::Instant::now();
    let destroyed = radios.destroy(bed.get().id()).await;
    super::probe::took(&label, "radios.destroy", began);
    super::probe::kmsg(&format!("{label} release ends"));
    destroyed?;
    let began = std::time::Instant::now();
    let cleared = links.clear_node(bed).await;
    super::probe::took(&label, "links.clear_node", began);
    cleared
}

/// Makes `bed`'s radios and moves them into its namespace, as the setup did. Their `card_max` is
/// not read again: the regdb does not change during a run.
async fn build<R: Radios>(radios: &R, bed: Placed<'_, &NodeBed>) -> Result<(), PortError> {
    let label = format!("build node={}", bed.get().id());
    for radio in bed.get().radios() {
        let began = std::time::Instant::now();
        let created = radios.create(radio).await?;
        super::probe::took(&label, &format!("create {radio}"), began);
        let began = std::time::Instant::now();
        radios.move_to(bed.netns().place(created)?).await?;
        super::probe::took(&label, &format!("move_to {radio}"), began);
    }
    Ok(())
}

/// The work a node's turn waits for: the node, the work, and the span it runs in, its step's in its
/// event's.
struct Started<'a, C> {
    node: NodeId,
    work: Work<'a, C>,
    span: Span,
}

/// What a play acts on, and the events that take their turns on the nodes.
struct Stage<'a, A, P: PortSet> {
    air: &'a mut A,
    links: &'a mut LinkUpdates,
    eud_links: &'a P::Links,
    radar: &'a mut P::Radar,
    /// Each node's prepared container.
    prepared: &'a [(NodeId, Prepared<P>)],
    namespaces: &'a [NetnsFd],
    nodes: &'a [NodeBed],
    log: &'a mut EventLog,
    start: Instant,
    /// The events waiting for their node's turn, in the order they came.
    waiting: BTreeMap<NodeId, VecDeque<Event>>,
    /// The event under way on each node that has one.
    underway: BTreeMap<NodeId, Underway>,
    /// MEASURE (#489, throwaway).
    measured: Measured,
}

/// MEASURE (#489, throwaway): the ticks' lateness and the rows' writes on the play loop, logged
/// once when the play ends (its future dropped).
#[derive(Debug, Default)]
struct Measured {
    ticks: u64,
    max_late: Duration,
    over_1ms: u64,
    over_10ms: u64,
    rows: u64,
    max_write: Duration,
    max_event_late: Duration,
}

impl Measured {
    fn tick(&mut self, deadline: Instant) {
        let late = Instant::now().saturating_duration_since(deadline);
        self.ticks = self.ticks.saturating_add(1);
        self.max_late = self.max_late.max(late);
        if late > Duration::from_millis(1) {
            self.over_1ms = self.over_1ms.saturating_add(1);
        }
        if late > Duration::from_millis(10) {
            self.over_10ms = self.over_10ms.saturating_add(1);
        }
    }

    fn row(&mut self, write: Duration, late: Duration) {
        self.rows = self.rows.saturating_add(1);
        self.max_write = self.max_write.max(write);
        self.max_event_late = self.max_event_late.max(late);
    }
}

impl Drop for Measured {
    fn drop(&mut self) {
        info!(
            ticks = self.ticks,
            max_late_us = self.max_late.as_micros(),
            over_1ms = self.over_1ms,
            over_10ms = self.over_10ms,
            rows = self.rows,
            max_write_us = self.max_write.as_micros(),
            max_event_late_ms = self.max_event_late.as_millis(),
            "measure: tick lateness"
        );
    }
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
        Instant::now().saturating_duration_since(self.start)
    }

    /// Does `cue`; returns the work it started, if it did.
    async fn cue(&mut self, cue: Cue) -> Cued<'a, P> {
        // The time it is done at: late, the links of its own time would take the moving nodes
        // back, and undo what a tick or an event set since (ADR-124).
        let now = self.now();
        let event = match cue {
            Cue::JamEnds { at, node, band } => {
                let span = info_span!("jam_end", %node, %band);
                self.jam_ends(at, node, band, now).instrument(span).await?;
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
        self.act(event, now).instrument(event_span(event)).await?;
        Ok(None)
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
        let t_s = at.as_secs_f64();
        let late_ms = late.as_millis();
        info!(t_s, late_ms, kind = %EventKind::JamBand, %node, %band, links, "jammer ends");
        self.record(EventRow::jam_end(at, node, band, late, links))
            .await
    }

    /// Does `event`, which takes no turn on a node, at the run's time `now`.
    async fn act(&mut self, event: Event, now: Duration) -> Result<(), PlayError> {
        let late = now.saturating_sub(event.at);
        let late_ms = late.as_millis();
        let t_s = event.at.as_secs_f64();
        let kind = event.action.kind();
        let failed = |source| PlayError::Event { event, source };
        let detail = match event.action {
            Action::Link { .. } | Action::Jam { .. } => {
                let links = self.set_links_at(now).await.map_err(failed)?;
                info!(t_s, late_ms, %kind, event = %event.action, links, "event");
                Detail::Medium { links }
            }
            Action::Eud { node, change } => {
                let link = match change {
                    EudChange::Attach => EudLink::Attached,
                    EudChange::Detach => EudLink::Detached,
                };
                let end = EudVeth::new(node, link).eud_end();
                let end =
                    place_among(self.namespaces, end).ok_or(PlayError::NotInTheTestbed(event))?;
                self.eud_links.set_state(end).await.map_err(failed)?;
                info!(t_s, late_ms, %kind, event = %event.action, "event");
                Detail::Plain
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
                Detail::Placeholder
            }
            // They take their turn on their node.
            Action::Power { .. } | Action::Radar { .. } => return Ok(()),
        };
        self.record(EventRow::of(event.action, event.at, late, detail))
            .await
    }

    /// Writes `row` into the run's `events.csv`.
    async fn record(&mut self, row: EventRow) -> Result<(), PlayError> {
        let began = std::time::Instant::now();
        let written = self.log.record(row).await;
        self.measured.row(began.elapsed(), row.late);
        written.map_err(PlayError::EventLog)
    }

    /// The end of `node`'s work: its turn goes on, or the work's failure ends the play.
    async fn job_done(&mut self, node: NodeId, done: Result<(), PortError>) -> Cued<'a, P> {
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
    async fn advance(&mut self, node: NodeId) -> Cued<'a, P> {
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
                    span: event_span(event),
                };
                self.underway.insert(node, underway);
                continue;
            };
            let Some((&step, rest)) = underway.steps.split_first() else {
                let span = underway.span.clone();
                self.log_done(&underway).instrument(span).await?;
                continue;
            };
            underway.steps = rest;
            let event = underway.event;
            let failed = |source| PlayError::Event { event, source };
            let in_step = step.span(&underway.span);
            info!(
                %node,
                step = step.kind(),
                event_at_s = event.at.as_secs_f64(),
                t = super::probe::t(),
                "probe: step begins"
            );
            let work = match step {
                Step::Off => {
                    underway.off = Some(self.off(node, event).instrument(in_step.clone()).await?);
                    None
                }
                Step::Clear => Some(Work::Clear(bed(self.nodes, self.namespaces, node, event)?)),
                Step::Build => Some(Work::Build(bed(self.nodes, self.namespaces, node, event)?)),
                Step::On => {
                    let on = self.on(node).instrument(in_step.clone()).await;
                    underway.on = Some(on.map_err(failed)?);
                    None
                }
                Step::Job(job) => Some(Work::Job(job, container(self.prepared, node, event)?)),
                Step::Radar => {
                    let radio = Radio::new(node, Band::Mesh5);
                    let began = std::time::Instant::now();
                    let pulsed = self
                        .radar
                        .simulate_radar(radio)
                        .instrument(in_step.clone())
                        .await;
                    super::probe::took(&format!("radar node={node}"), "simulate_radar", began);
                    pulsed.map_err(failed)?;
                    None
                }
            };
            self.underway.insert(node, underway);
            if let Some(work) = work {
                return Ok(Some(Started {
                    node,
                    work,
                    span: in_step,
                }));
            }
        }
    }

    /// Takes `node` off the air for `event`: its links cut and its EUD port down, so its EUD
    /// loses its carrier. Returns the run's time of the cut.
    async fn off(&mut self, node: NodeId, event: Event) -> Result<Duration, PlayError> {
        let failed = |source| PlayError::Event { event, source };
        let bed = bed(self.nodes, self.namespaces, node, event)?;
        let at = self.now();
        let label = format!("off node={node} event_at={:?}", event.at);
        let began = std::time::Instant::now();
        self.links.power_off(node);
        self.set_links_at(at).await.map_err(failed)?;
        super::probe::took(&label, "set_links_at", began);
        if let Some(port) = bed.eud_port() {
            let began = std::time::Instant::now();
            self.eud_links.set_state(port).await.map_err(failed)?;
            super::probe::took(&label, "set_state(eud port down)", began);
        }
        Ok(at)
    }

    /// Puts `node` on the air: its links set again. Returns the run's time of the links.
    async fn on(&mut self, node: NodeId) -> Result<Duration, PortError> {
        let at = self.now();
        let began = std::time::Instant::now();
        self.links.power_on(node);
        self.set_links_at(at).await?;
        super::probe::took(&format!("on node={node}"), "set_links_at", began);
        Ok(at)
    }

    /// Logs an event that took its turn, once done, and writes its row.
    async fn log_done(&mut self, underway: &Underway) -> Result<(), PlayError> {
        let event = underway.event;
        let t_s = event.at.as_secs_f64();
        let late = underway.began.saturating_sub(event.at);
        let late_ms = late.as_millis();
        let kind = event.action.kind();
        let detail = match event.action {
            Action::Radar { node } => {
                let radio = Radio::new(node, Band::Mesh5);
                info!(t_s, late_ms, %kind, event = %event.action, %radio, "event");
                Detail::Plain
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
                Detail::Power {
                    took,
                    off: underway.off,
                    on: underway.on,
                }
            }
        };
        self.record(EventRow::of(event.action, event.at, late, detail))
            .await
    }

    /// Sets the links that changed by `now`, the run's time the set is made at (ADR-124); returns
    /// how many directions it set.
    async fn set_links_at(&mut self, now: Duration) -> Result<usize, PortError> {
        let changes = self.links.changes_at(now);
        if !changes.is_empty() {
            self.air.set(&changes).await?;
        }
        Ok(changes.len())
    }
}

/// `node`'s part of the testbed among `nodes`, in its namespace among `namespaces`, which `event`
/// acts on.
fn bed<'a>(
    nodes: &'a [NodeBed],
    namespaces: &'a [NetnsFd],
    node: NodeId,
    event: Event,
) -> Result<Placed<'a, &'a NodeBed>, PlayError> {
    nodes
        .iter()
        .find(|bed| bed.id() == node)
        .and_then(|bed| place_among(namespaces, bed))
        .ok_or(PlayError::NotInTheTestbed(event))
}

/// `node`'s container among `prepared`, which `event` acts on.
fn container<P>(prepared: &[(NodeId, P)], node: NodeId, event: Event) -> Result<&P, PlayError> {
    prepared
        .iter()
        .find_map(|(n, container)| (*n == node).then_some(container))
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
