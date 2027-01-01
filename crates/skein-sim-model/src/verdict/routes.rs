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
//!   comes back to a node before reaching it, with each node's last dump in that second (its
//!   snapshot), in a loop that shares at least two nodes with one of the second before's towards
//!   the same originator (T12, ADR-205): the same loop, turned round or with a node more or less. A
//!   loop in one snapshot alone is a transient loop of convergence (04 §6.3), and so is a front that
//!   moves on pair by pair, each loop sharing one node with the one before. The nodes' dumps answer
//!   a few milliseconds apart, so a loop that lasts less may be seen or missed.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::radio::Band;

use super::Window;
use super::statistics::YesNo;
use super::{events_in, picks};
use crate::records::{PlayedEvent, RouteSample};
use crate::scenario::{LinkChangeKind, Played, PowerChange, Routes, SwitchCause};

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
        .filter(|&n| picks(node, n))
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

/// Whether `event` takes `node`'s route to `originator`, `hop`, off its way: a cut or degraded link
/// the route goes over, on its band, or a node it goes through that went down, crashed or rebooted.
fn takes_off(event: &PlayedEvent, node: NodeId, originator: NodeId, hop: Hop) -> bool {
    match event.played {
        Played::Link {
            link,
            change: LinkChangeKind::Cut | LinkChangeKind::Degrade,
            ..
        } => {
            let [a, b] = link.nodes();
            let over = (node == a && hop.next_hop == b) || (node == b && hop.next_hop == a);
            over && picks(event.played.band(), hop.band)
        }
        Played::Power {
            node: off,
            change: PowerChange::Down | PowerChange::Crash | PowerChange::Reboot,
        } => node != off && originator != off && hop.next_hop == off,
        // A gray link is no cause of a route switch (`SwitchCause::of`), so no route switch follows
        // one.
        Played::Link {
            change: LinkChangeKind::Restore | LinkChangeKind::Gray,
            ..
        }
        | Played::Power {
            change: PowerChange::Up,
            ..
        }
        | Played::Radar { .. }
        | Played::Uplink { .. }
        | Played::Eud { .. }
        | Played::Jam { .. } => false,
    }
}

/// `route_switch_s` of `routes` after each event of `cause` among `events`.
pub(super) fn route_switch(
    tables: &Tables,
    events: &[PlayedEvent],
    cause: SwitchCause,
    routes: Routes,
    window: Window,
) -> Vec<(Duration, f64)> {
    let mut samples = Vec::new();
    for (event, horizon) in events_in(events, window, cause.kind(), |_| ()) {
        let after = Window {
            start: event.at,
            end: horizon,
        };
        for node in tables.nodes().filter(|&n| picks(routes.node, n)) {
            let Some(before) = tables.last(node, event.at) else {
                continue;
            };
            for (&originator, &hop) in &before.routes {
                if !picks(routes.originator, originator) || !takes_off(event, node, originator, hop)
                {
                    continue;
                }
                let switched = tables
                    .dumps(node, after)
                    .filter(|&(t, _)| t > event.at)
                    .find(|(_, dump)| {
                        dump.routes
                            .get(&originator)
                            .is_some_and(|&now| !takes_off(event, node, originator, now))
                    });
                let value = switched.map_or(f64::INFINITY, |(t, _)| {
                    t.saturating_sub(event.at).as_secs_f64()
                });
                samples.push((event.at, value));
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
    for node in tables.nodes().filter(|&n| picks(routes.node, n)) {
        // Each originator's route at the last dump that held it, and the changes so far.
        let mut seen: BTreeMap<NodeId, (Hop, u32)> = BTreeMap::new();
        for (_, dump) in tables.dumps(node, window) {
            for (&originator, &hop) in &dump.routes {
                if !picks(routes.originator, originator) {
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

/// A loop of next hops towards an originator, as the nodes on its cycle.
type Cycle = BTreeSet<NodeId>;

/// The nodes a loop of a snapshot shares with one of the second before's, at least, for the two to
/// be one loop that lasted (ADR-205): a loop turned round, or with a node more or less, shares two;
/// a front moving on pair by pair shares one.
const LASTING_LOOP_SHARES: usize = 2;

/// Whether a loop of `now` is one of `before` that lasted: they share [`LASTING_LOOP_SHARES`]
/// nodes.
fn lasted(now: &BTreeSet<Cycle>, before: &BTreeSet<Cycle>) -> bool {
    now.iter().any(|cycle| {
        before
            .iter()
            .any(|earlier| cycle.intersection(earlier).count() >= LASTING_LOOP_SHARES)
    })
}

/// `looped` towards `originator`, or every node of the run of `nodes`.
pub(super) fn looped(
    tables: &Tables,
    nodes: &BTreeSet<NodeId>,
    originator: Option<NodeId>,
    window: Window,
) -> YesNo {
    // Each second's snapshot: each node's last dump in it.
    let mut seconds: BTreeMap<u64, BTreeMap<NodeId, &Dump>> = BTreeMap::new();
    for node in tables.nodes() {
        for (t, dump) in tables.dumps(node, window) {
            seconds.entry(t.as_secs()).or_default().insert(node, dump);
        }
    }
    let originators: Vec<NodeId> = nodes
        .iter()
        .copied()
        .filter(|&o| picks(originator, o))
        .collect();
    let mut marks = Vec::new();
    // The loops of the second before, towards each originator.
    let mut before: Option<(u64, BTreeMap<NodeId, BTreeSet<Cycle>>)> = None;
    for (&second, snapshot) in &seconds {
        let now: BTreeMap<NodeId, BTreeSet<Cycle>> = originators
            .iter()
            .map(|&towards| (towards, loops(towards, &next_hops(snapshot, towards))))
            .collect();
        let previous = before
            .as_ref()
            .filter(|&&(of, _)| of.checked_add(1) == Some(second))
            .map(|(_, loops)| loops);
        for (towards, cycles) in &now {
            let counted = previous
                .and_then(|previous| previous.get(towards))
                .is_some_and(|earlier| lasted(cycles, earlier));
            marks.push((Duration::from_secs(second), counted));
        }
        before = Some((second, now));
    }
    YesNo(marks)
}

/// Each node's next hop towards `towards` in `snapshot`, of the nodes with a route to it.
fn next_hops(snapshot: &BTreeMap<NodeId, &Dump>, towards: NodeId) -> BTreeMap<NodeId, NodeId> {
    snapshot
        .iter()
        .filter_map(|(&node, dump)| dump.routes.get(&towards).map(|hop| (node, hop.next_hop)))
        .collect()
}

/// The loops of `next`, each node's next hop towards `towards`: following it from some node comes
/// back to a node before reaching `towards`, and the nodes it then goes round are a loop.
fn loops(towards: NodeId, next: &BTreeMap<NodeId, NodeId>) -> BTreeSet<Cycle> {
    let mut found = BTreeSet::new();
    for &start in next.keys() {
        let mut path = Vec::new();
        let mut at = start;
        // Where on the path the walk came back to, if it did.
        let back = loop {
            if at == towards {
                break None;
            }
            if let Some(from) = path.iter().position(|&node| node == at) {
                break Some(from);
            }
            path.push(at);
            match next.get(&at) {
                Some(&hop) => at = hop,
                None => break None,
            }
        };
        if let Some(from) = back {
            found.insert(path.into_iter().skip(from).collect());
        }
    }
    found
}

#[cfg(test)]
mod tests;
