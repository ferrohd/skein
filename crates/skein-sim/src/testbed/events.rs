// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's events on the testbed (08 §2.4, ADR-092, ADR-107). [`play`] keeps the links in
//! wmediumd following the nodes every [`UPDATE_PERIOD`] (ADR-105) and does each event at its time
//! from the run's t = 0:
//! - **link events and jammers:** the links they change are set at once, at the event's time, not
//!   at the next tick; a jammer's end is a cue of its own. What they do is part of the link plan
//!   ([`Impairments`](crate::link::Impairments)), so events at t = 0 are already in the links set
//!   before the boot;
//! - **`eud_attach`, `eud_detach`:** the EUD's end of its link up or down, so the node's EUD port
//!   gets or loses its carrier, as when the EUD was plugged in at the start;
//! - **`radar`:** a radar pulse on the node's `mesh5` radio;
//! - **uplink events:** logged; they are placeholders until S6.01 gives the gateways a WAN.
//!
//! Each event is logged once done, with the run's time and how late it came. What link events do
//! is a function of the time, so link events at one time take effect together: the first of them
//! sets the links they all change, and logs how many. An event that fails ends the play, as a
//! failed link update does. The testbed does not run a node's power events (`node_down`,
//! `node_up`, `crash`, `reboot`) yet: S2.09b.

use std::convert::Infallible;
use std::future;
use std::time::Duration;

use skein_common::config::NodeId;
use skein_common::regulatory::Band;
use thiserror::Error;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{debug, info};

use super::air::{LinkUpdates, UPDATE_PERIOD};
use super::netns::NetnsFd;
use super::plan::{EudVeth, Netns, Radio};
use super::ports::{Air, Links, PortError, Radar};
use crate::scenario::{Action, EudChange, EudLink, Event, EventKind, JamLength, Timeline};

/// What the events act on besides the medium: the EUD links and the radios' radar.
#[derive(Debug)]
pub struct Targets<'a, L, D> {
    /// The EUD links.
    pub links: &'a mut L,
    /// The radios' radar.
    pub radar: &'a mut D,
    /// The testbed's namespaces, the EUDs' among them.
    pub namespaces: &'a [NetnsFd],
}

/// The first event of `timeline` the testbed does not run yet: a node's power (S2.09b).
#[must_use]
pub fn not_yet_played(timeline: &Timeline) -> Option<&Event> {
    timeline.iter().find(|event| match event.action {
        Action::Power { .. } => true,
        Action::Radar { .. }
        | Action::Uplink { .. }
        | Action::Eud { .. }
        | Action::Link { .. }
        | Action::Jam { .. } => false,
    })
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
/// and each event at its time. A tick missed while the loop was busy is skipped, not made up; an
/// event that comes late is done at once. Returns only when an update or an event fails.
///
/// # Errors
/// [`PlayError`]: the first link update or event that fails.
pub async fn play<A, L, D>(
    air: &mut A,
    links: &mut LinkUpdates,
    timeline: &Timeline,
    targets: Targets<'_, L, D>,
    start: Instant,
) -> Result<Infallible, PlayError>
where
    A: Air + Send,
    L: Links + Send,
    D: Radar + Send,
{
    let mut stage = Stage {
        air,
        links,
        targets,
    };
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
        tokio::select! {
            // A cue and a tick due together: the cue first, so the tick finds its links set.
            biased;
            () = next_cue => {
                if let Some(cue) = cues.next() {
                    let late = Instant::now().saturating_duration_since(
                        start.checked_add(cue.at()).unwrap_or(start),
                    );
                    stage.perform(cue, late).await?;
                }
            }
            now = ticks.tick() => {
                let changes = stage.links.changes_at(now.saturating_duration_since(start));
                if !changes.is_empty() {
                    debug!(changes = changes.len(), "links follow the nodes");
                    stage.air.set(&changes).await.map_err(PlayError::Links)?;
                }
            }
        }
    }
}

/// What a play acts on.
struct Stage<'a, A, L, D> {
    air: &'a mut A,
    links: &'a mut LinkUpdates,
    targets: Targets<'a, L, D>,
}

impl<A, L, D> Stage<'_, A, L, D>
where
    A: Air + Send,
    L: Links + Send,
    D: Radar + Send,
{
    /// Does `cue`, which came `late`.
    async fn perform(&mut self, cue: Cue, late: Duration) -> Result<(), PlayError> {
        let late_ms = late.as_millis();
        let event = match cue {
            Cue::JamEnds { at, node, band } => {
                let links = self.set_links_at(at).await.map_err(PlayError::Links)?;
                let t_s = at.as_secs_f64();
                info!(t_s, late_ms, kind = %EventKind::JamBand, %node, %band, links, "jammer ends");
                return Ok(());
            }
            Cue::Event(event) => event,
        };
        let t_s = event.at.as_secs_f64();
        let kind = event.action.kind();
        let failed = |source| PlayError::Event { event, source };
        match event.action {
            Action::Link { .. } | Action::Jam { .. } => {
                let links = self.set_links_at(event.at).await.map_err(failed)?;
                info!(t_s, late_ms, %kind, event = %event.action, links, "event");
            }
            Action::Eud { node, change } => {
                let link = match change {
                    EudChange::Attach => EudLink::Attached,
                    EudChange::Detach => EudLink::Detached,
                };
                let netns = self
                    .targets
                    .namespaces
                    .iter()
                    .find(|netns| netns.netns() == Netns::Eud(node))
                    .ok_or(PlayError::NotInTheTestbed(event))?;
                let end = EudVeth::new(node, link).eud_end();
                self.targets
                    .links
                    .set_state(end, netns)
                    .await
                    .map_err(failed)?;
                info!(t_s, late_ms, %kind, event = %event.action, "event");
            }
            Action::Radar { node } => {
                let radio = Radio::new(node, Band::Mesh5);
                self.targets
                    .radar
                    .simulate_radar(radio)
                    .await
                    .map_err(failed)?;
                info!(t_s, late_ms, %kind, event = %event.action, %radio, "event");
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
            }
            Action::Power { .. } => return Err(PlayError::NotYet(event)),
        }
        Ok(())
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
    /// An event the testbed does not run yet.
    #[error("{0}: the testbed runs a node's power events from S2.09b")]
    NotYet(Event),
}

impl PlayError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Links(_) => "links-failed",
            Self::NotInTheTestbed(_) => "event-target-missing",
            Self::Event { .. } => "event-failed",
            Self::NotYet(_) => "event-not-yet",
        }
    }
}

#[cfg(test)]
mod tests;
