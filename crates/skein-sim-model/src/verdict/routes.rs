// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The routing metrics' samples (ADR-133), from each node's dumps of its best routes
//! (`originators.csv`), one a second; the rows of one dump share its time. A route is its next hop
//! and the band it goes out on. Each sample is within the assert's window `[start, end)`:
//!
//! - **`formation_s`:** per node, the time from the window's start to its first dump that holds a
//!   route to every other node of the run; infinite if none does (T1).
//! - **`route_switch_s`:** for each event of the kind in the window, each route that went through
//!   what the event acted on at the node's last dump before it: over the link (`link_cut`,
//!   `link_degrade`: each end's routes through the other, on the event's band if it has one), or
//!   through the node (`crash`, `node_down`, `reboot`: every other node's routes through it, to
//!   any other originator). The sample is the time from the event's start to the first dump that
//!   shows the route another way, until the next event of the kind or the window's end; infinite
//!   if none does. A route that only vanishes has not switched (T3, T12).
//! - **`route_changes_per_min`:** per node and originator it has a route to, the changes of the
//!   route between two dumps in a row that hold it, per minute of the window: a route lost and
//!   found again the same way is no change (T15).
//! - **`looped`:** each second and originator, whether following the next hops from some node
//!   comes back to a node before reaching it, with each node's last dump in that second (T12). The
//!   nodes' dumps answer a few milliseconds apart, so a loop that lasts less may be seen or missed.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::regulatory::Band;

use super::samples::Window;
use super::statistics::Samples;
use crate::records::{Acted, PlayedEvent, RouteSample};
use crate::scenario::{Routes, SwitchCause};

/// The seconds in a minute.
const SECONDS_PER_MINUTE: f64 = 60.0;

/// Where a route goes: its next hop, out of which band's interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hop {
    next_hop: NodeId,
    band: Band,
}

/// A node's dump: its route to each originator.
#[derive(Debug, Clone, Default)]
struct Dump {
    routes: BTreeMap<NodeId, Hop>,
}

/// Each node's dumps, by the time they answered.
#[derive(Debug, Clone, Default)]
pub(super) struct Tables(BTreeMap<NodeId, BTreeMap<Duration, Dump>>);

impl Tables {
    /// The dumps that `samples`, `originators.csv`'s rows, make.
    pub(super) fn of(samples: &[RouteSample]) -> Self {
        let mut tables: BTreeMap<NodeId, BTreeMap<Duration, Dump>> = BTreeMap::new();
        for sample in samples {
            tables
                .entry(sample.node)
                .or_default()
                .entry(sample.t)
                .or_default()
                .routes
                .insert(
                    sample.originator,
                    Hop {
                        next_hop: sample.next_hop,
                        band: sample.band,
                    },
                );
        }
        Self(tables)
    }

    /// `node`'s dumps that answered in `window`, in time order.
    fn dumps(&self, node: NodeId, window: Window) -> impl Iterator<Item = (Duration, &Dump)> {
        self.0
            .get(&node)
            .into_iter()
            .flat_map(move |dumps| dumps.range(window.start..window.end))
            .map(|(&t, dump)| (t, dump))
    }

    /// `node`'s last dump that answered at or before `at`.
    fn last(&self, node: NodeId, at: Duration) -> Option<&Dump> {
        self.0
            .get(&node)
            .and_then(|dumps| dumps.range(..=at).next_back())
            .map(|(_, dump)| dump)
    }

    /// The nodes with dumps.
    fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.0.keys().copied()
    }
}

/// `formation_s` of the run of `nodes`, of `node` alone or of every node.
pub(super) fn formation(
    tables: &Tables,
    nodes: &BTreeSet<NodeId>,
    node: Option<NodeId>,
    window: Window,
) -> Vec<f64> {
    nodes
        .iter()
        .copied()
        .filter(|&n| node.is_none_or(|only| only == n))
        .map(|n| {
            let others: BTreeSet<NodeId> = nodes.iter().copied().filter(|&o| o != n).collect();
            if others.is_empty() {
                return 0.0;
            }
            tables
                .dumps(n, window)
                .find(|(_, dump)| others.iter().all(|o| dump.routes.contains_key(o)))
                .map_or(f64::INFINITY, |(t, _)| {
                    t.saturating_sub(window.start).as_secs_f64()
                })
        })
        .collect()
}

/// Whether `event`, of `cause`, takes `node`'s route to `originator`, `hop`, off its way.
fn takes_off(
    cause: SwitchCause,
    event: &PlayedEvent,
    node: NodeId,
    originator: NodeId,
    hop: Hop,
) -> bool {
    match (cause, event.on) {
        (SwitchCause::LinkCut | SwitchCause::LinkDegrade, Acted::Link(link)) => {
            let [a, b] = link.nodes();
            let over = (node == a && hop.next_hop == b) || (node == b && hop.next_hop == a);
            over && event.band.is_none_or(|band| band == hop.band)
        }
        (SwitchCause::Crash | SwitchCause::NodeDown | SwitchCause::Reboot, Acted::Node(off)) => {
            node != off && originator != off && hop.next_hop == off
        }
        // An event whose targets are not its kind's: `events.csv`'s reader refuses it.
        (SwitchCause::LinkCut | SwitchCause::LinkDegrade, Acted::Node(_))
        | (SwitchCause::Crash | SwitchCause::NodeDown | SwitchCause::Reboot, Acted::Link(_)) => {
            false
        }
    }
}

/// `route_switch_s` of `routes` after each event of `cause` among `events`.
pub(super) fn route_switch(
    tables: &Tables,
    events: &[PlayedEvent],
    cause: SwitchCause,
    routes: Routes,
    window: Window,
) -> Vec<f64> {
    let mut events: Vec<&PlayedEvent> = events
        .iter()
        .filter(|event| event.kind == cause.kind() && window.contains(event.at))
        .collect();
    events.sort_by_key(|event| event.at);
    let mut samples = Vec::new();
    for (i, event) in events.iter().enumerate() {
        let horizon = events
            .get(i.saturating_add(1))
            .map_or(window.end, |next| next.at);
        let after = Window {
            start: event.at,
            end: horizon,
        };
        for node in tables
            .nodes()
            .filter(|&n| routes.node.is_none_or(|only| only == n))
        {
            let Some(before) = tables.last(node, event.at) else {
                continue;
            };
            for (&originator, &hop) in &before.routes {
                if routes.originator.is_some_and(|only| only != originator)
                    || !takes_off(cause, event, node, originator, hop)
                {
                    continue;
                }
                let switched = tables
                    .dumps(node, after)
                    .filter(|&(t, _)| t > event.at)
                    .find(|(_, dump)| {
                        dump.routes
                            .get(&originator)
                            .is_some_and(|&now| !takes_off(cause, event, node, originator, now))
                    });
                samples.push(switched.map_or(f64::INFINITY, |(t, _)| {
                    t.saturating_sub(event.at).as_secs_f64()
                }));
            }
        }
    }
    samples
}

/// `route_changes_per_min` of `routes`.
pub(super) fn route_changes(tables: &Tables, routes: Routes, window: Window) -> Vec<f64> {
    let minutes = window.end.saturating_sub(window.start).as_secs_f64() / SECONDS_PER_MINUTE;
    if minutes <= 0.0 {
        return Vec::new();
    }
    let mut samples = Vec::new();
    for node in tables
        .nodes()
        .filter(|&n| routes.node.is_none_or(|only| only == n))
    {
        // Each originator's route at the last dump that held it, and the changes so far.
        let mut seen: BTreeMap<NodeId, (Hop, u32)> = BTreeMap::new();
        for (_, dump) in tables.dumps(node, window) {
            for (&originator, &hop) in &dump.routes {
                if routes.originator.is_some_and(|only| only != originator) {
                    continue;
                }
                seen.entry(originator)
                    .and_modify(|(last, changes)| {
                        if *last != hop {
                            *last = hop;
                            *changes = changes.saturating_add(1);
                        }
                    })
                    .or_insert((hop, 0));
            }
        }
        samples.extend(
            seen.values()
                .map(|&(_, changes)| f64::from(changes) / minutes),
        );
    }
    samples
}

/// `looped` towards `originator`, or every node of the run of `nodes`.
pub(super) fn looped(
    tables: &Tables,
    nodes: &BTreeSet<NodeId>,
    originator: Option<NodeId>,
    window: Window,
) -> Samples {
    // Each second's last dump of each node.
    let mut seconds: BTreeMap<u64, BTreeMap<NodeId, &Dump>> = BTreeMap::new();
    for node in tables.nodes() {
        for (t, dump) in tables.dumps(node, window) {
            seconds.entry(t.as_secs()).or_default().insert(node, dump);
        }
    }
    let (mut yes, mut all) = (0_u64, 0_u64);
    for snapshot in seconds.values() {
        for &towards in nodes
            .iter()
            .filter(|&&o| originator.is_none_or(|only| only == o))
        {
            let next: BTreeMap<NodeId, NodeId> = snapshot
                .iter()
                .filter_map(|(&node, dump)| {
                    dump.routes.get(&towards).map(|hop| (node, hop.next_hop))
                })
                .collect();
            all = all.saturating_add(1);
            if loops(towards, &next) {
                yes = yes.saturating_add(1);
            }
        }
    }
    Samples::Rate { yes, of: all }
}

/// Whether following `next`, each node's next hop towards `towards`, from some node comes back to
/// a node before reaching it.
fn loops(towards: NodeId, next: &BTreeMap<NodeId, NodeId>) -> bool {
    next.keys().any(|&start| {
        let mut visited = BTreeSet::new();
        let mut at = start;
        while at != towards {
            if !visited.insert(at) {
                return true;
            }
            match next.get(&at) {
                Some(&hop) => at = hop,
                None => return false,
            }
        }
        false
    })
}

#[cfg(test)]
mod tests;
