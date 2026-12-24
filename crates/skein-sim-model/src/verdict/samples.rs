// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Each metric's samples (ADR-127), from what the run measured, in the assert's window
//! `[start, end)`:
//!
//! - **`delivered`:** for each datagram sent in the window, whether each of its expected
//!   receivers got it, whenever it arrived. A datagram to a node expects that node; one to a group
//!   expects every EUD of the run but its sender's (`cot`, `geochat`) or every node but its
//!   sender (`ptt`), as the testbed sends them (ADR-121).
//! - **`delay_s`:** each received datagram sent in the window: when it arrived less when it was
//!   sent (RFC 7679's one-way delay).
//! - **`pdv_s`:** the same less the lowest of its sender and receiver (RFC 5481 §4.2's PDV).
//! - **`gap_s`:** each silence between two arrivals in the window at a receiver from a sender.
//! - **`reroute_s`:** for each selected event in the window and each sender–receiver pair that got
//!   something before it, the longest silence from the gap that spans the event until the next
//!   selected event or the window's end (RFC 6412's loss-of-connectivity period); infinite if
//!   nothing arrived after it.
//! - **`throughput_mbps`:** a datagram flow's megabits at each of its receivers in each whole
//!   second of the window cut to the flow's, from its start, seconds without any counted as 0; a
//!   stream flow's `received` seconds that lie within that window.
//!
//! `reroute_s` and `throughput_mbps` take the window cut to the flow's own, so a flow that ended
//! is not counted as broken. Every window ends when the run's measurements do: a run stopped
//! early has none after its stop.
//! - **Sessions:** each session started in the window: completed or not, and the time from its
//!   start to its handshake's end, its response's first byte or its last, if it got there.
//! - **Airtime:** each band's second that starts in the window: its share in percent.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;

use super::VerdictError;
use super::radio;
use super::routes::{self, Tables};
use super::statistics::Samples;
use crate::records::{
    ChannelSecond, Datagram, DatagramEvent, Destination, FlowRecords, Measurements, Progress,
    Session, SessionOutcome, StreamSecond,
};
use crate::scenario::{
    AirtimeMeasure, Assert, BulkLoad, DatagramMeasure, EventKind, Flow, FlowName, Metric, Pairs,
    Run, SessionMeasure, Traffic,
};

/// Bits in a megabit.
const BITS_PER_MEGABIT: f64 = 1e6;

/// A window of the run: `[start, end)`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Window {
    pub(super) start: Duration,
    pub(super) end: Duration,
}

impl Window {
    pub(super) fn contains(self, t: Duration) -> bool {
        self.start <= t && t < self.end
    }
}

/// `assert`'s samples, from what `run` measured.
///
/// # Errors
/// [`VerdictError`] if `measured` lacks the records of the assert's flow, or holds other ones.
#[expect(
    clippy::too_many_lines,
    reason = "an arm per metric, each with its records"
)]
pub(super) fn samples(
    assert: &Assert,
    run: &Run,
    measured: &Measurements,
) -> Result<Samples, VerdictError> {
    let window = Window {
        start: assert.window().start(),
        end: assert.window().end(run.duration()).min(measured.end),
    };
    match assert.metric() {
        Metric::Datagrams { measure, of } => {
            let rows = datagrams(measured, &of.flow)?;
            Ok(match measure {
                DatagramMeasure::Delivered => delivered(rows, of, &pairs(run, &of.flow), window),
                DatagramMeasure::Delay => Samples::Trend(
                    delays(rows, of, window)
                        .map(|(_, delay)| seconds(delay))
                        .collect(),
                ),
                DatagramMeasure::Pdv => Samples::Trend(pdv(rows, of, window)),
                DatagramMeasure::Gap => Samples::Trend(gaps(rows, of, window)),
            })
        }
        Metric::Reroute { of, after } => {
            let rows = datagrams(measured, &of.flow)?;
            let window = cut_to_flow(window, run, &of.flow);
            Ok(Samples::Trend(reroutes(rows, of, *after, measured, window)))
        }
        Metric::Throughput(of) => match measured.flows.get(&of.flow) {
            Some(FlowRecords::Datagrams(rows)) => {
                let window = cut_to_flow(window, run, &of.flow);
                let pairs = pairs(run, &of.flow);
                Ok(Samples::Trend(throughput(rows, of, &pairs, window)))
            }
            Some(FlowRecords::Stream(seconds)) => {
                let window = cut_to_flow(window, run, &of.flow);
                let pair = flow(run, &of.flow).and_then(stream_pair);
                Ok(Samples::Trend(stream_throughput(seconds, of, pair, window)))
            }
            Some(FlowRecords::Sessions(_)) => Err(VerdictError::OtherRecords(of.flow.clone())),
            None => Err(VerdictError::NoRecords(of.flow.clone())),
        },
        Metric::Sessions { measure, flow } => match measured.flows.get(flow) {
            Some(FlowRecords::Sessions(sessions)) => {
                Ok(session_samples(sessions, *measure, window))
            }
            Some(FlowRecords::Datagrams(_) | FlowRecords::Stream(_)) => {
                Err(VerdictError::OtherRecords(flow.clone()))
            }
            None => Err(VerdictError::NoRecords(flow.clone())),
        },
        Metric::Airtime { measure, band } => Ok(Samples::Trend(
            measured
                .channel
                .iter()
                .filter(|second| window.contains(second.t))
                .filter(|second| band.is_none_or(|band| second.band == band))
                .map(|second| share(second, *measure))
                .collect(),
        )),
        Metric::Formation { node } => Ok(Samples::Trend(routes::formation(
            &Tables::of(&measured.routes),
            &run.nodes().keys().copied().collect(),
            *node,
            window,
        ))),
        Metric::RouteSwitch { routes, after } => Ok(Samples::Trend(routes::route_switch(
            &Tables::of(&measured.routes),
            &measured.events,
            *after,
            *routes,
            window,
        ))),
        Metric::RouteChanges(routes) => Ok(Samples::Trend(routes::route_changes(
            &Tables::of(&measured.routes),
            *routes,
            window,
        ))),
        Metric::Looped { originator } => Ok(routes::looped(
            &Tables::of(&measured.routes),
            &run.nodes().keys().copied().collect(),
            *originator,
            window,
        )),
        Metric::Peers(of) => Ok(Samples::Trend(radio::peers(
            &measured.interfaces,
            &measured.stations,
            *of,
            window,
        ))),
        Metric::OnChannel(of) => Ok(radio::on_channel(&measured.interfaces, *of, window)),
        Metric::ChannelMhz { node, band } => Ok(Samples::Trend(radio::channel_mhz(
            &measured.interfaces,
            *node,
            *band,
            window,
        ))),
        Metric::ChannelMove { node } => Ok(Samples::Trend(radio::channel_move(
            &measured.interfaces,
            &measured.events,
            *node,
            window,
        ))),
        Metric::Frames(of) => Ok(Samples::Trend(radio::frames(
            &measured.airtime,
            &measured.channel,
            *of,
            window,
        ))),
        Metric::CategoryAirtime(of) => Ok(Samples::Trend(radio::airtime_pct(
            &measured.airtime,
            &measured.channel,
            *of,
            window,
        ))),
    }
}

/// The rows of datagram flow `flow`.
fn datagrams<'m>(
    measured: &'m Measurements,
    flow: &FlowName,
) -> Result<&'m [Datagram], VerdictError> {
    match measured.flows.get(flow) {
        Some(FlowRecords::Datagrams(rows)) => Ok(rows),
        Some(FlowRecords::Stream(_) | FlowRecords::Sessions(_)) => {
            Err(VerdictError::OtherRecords(flow.clone()))
        }
        None => Err(VerdictError::NoRecords(flow.clone())),
    }
}

/// The run's flow `name`.
fn flow<'r>(run: &'r Run, name: &FlowName) -> Option<&'r Flow> {
    run.traffic().iter().find(|flow| flow.name() == name)
}

/// `window` cut to flow `name`'s own.
fn cut_to_flow(window: Window, run: &Run, name: &FlowName) -> Window {
    flow(run, name).map_or(window, |flow| Window {
        start: window.start.max(flow.window().start()),
        end: window.end.min(flow.window().end(run.duration())),
    })
}

/// The sender–receiver pairs of datagram flow `name`: its two ends, or each sender with every
/// other member of its group, which is every EUD of the run for SA and chat and every node for
/// PTT (ADR-121); none for a flow of another kind.
fn pairs(run: &Run, name: &FlowName) -> BTreeSet<(NodeId, NodeId)> {
    let with_others = |senders: Vec<NodeId>, members: Vec<NodeId>| {
        senders
            .into_iter()
            .flat_map(|sender| {
                members
                    .iter()
                    .filter(move |&&member| member != sender)
                    .map(move |&member| (sender, member))
            })
            .collect()
    };
    let euds = || {
        run.nodes()
            .iter()
            .filter(|(_, node)| node.eud().is_some())
            .map(|(&id, _)| id)
            .collect()
    };
    match flow(run, name).map(Flow::traffic) {
        Some(Traffic::Probe(directed) | Traffic::Bulk { directed, .. }) => {
            BTreeSet::from([(directed.sender(), directed.receiver())])
        }
        Some(Traffic::Cot(reports) | Traffic::Geochat(reports)) => {
            with_others(reports.from().iter().collect(), euds())
        }
        Some(Traffic::Ptt { talkers, .. }) => with_others(
            talkers.iter().collect(),
            run.nodes().keys().copied().collect(),
        ),
        Some(
            Traffic::TcpTls(_)
            | Traffic::Internet { .. }
            | Traffic::VideoSource { .. }
            | Traffic::VideoSubscribe { .. },
        )
        | None => BTreeSet::new(),
    }
}

/// Whether `node` is the sender `of` takes, or it takes every sender.
fn from(of: &Pairs, node: NodeId) -> bool {
    of.sender.is_none_or(|sender| sender == node)
}

/// Whether `node` is the receiver `of` takes, or it takes every receiver.
fn to(of: &Pairs, node: NodeId) -> bool {
    of.receiver.is_none_or(|receiver| receiver == node)
}

/// `delivered`: a datagram to a node expects that node, one to the group every receiver the
/// flow's `pairs` give its sender.
fn delivered(
    rows: &[Datagram],
    of: &Pairs,
    pairs: &BTreeSet<(NodeId, NodeId)>,
    window: Window,
) -> Samples {
    let got: BTreeSet<(NodeId, u64, NodeId)> = rows
        .iter()
        .filter_map(|row| match row.event {
            DatagramEvent::Received { by, .. } => Some((row.sender, row.seq, by)),
            DatagramEvent::Sent { .. } => None,
        })
        .collect();
    let (mut yes, mut all) = (0_u64, 0_u64);
    for row in rows {
        let DatagramEvent::Sent { to: destination } = row.event else {
            continue;
        };
        if !window.contains(row.t) || !from(of, row.sender) {
            continue;
        }
        let expected: Vec<NodeId> = match destination {
            Destination::Node(node) => vec![node],
            Destination::Group => pairs
                .iter()
                .filter(|&&(sender, _)| sender == row.sender)
                .map(|&(_, receiver)| receiver)
                .collect(),
        };
        for receiver in expected.into_iter().filter(|&node| to(of, node)) {
            all = all.saturating_add(1);
            if got.contains(&(row.sender, row.seq, receiver)) {
                yes = yes.saturating_add(1);
            }
        }
    }
    Samples::Rate { yes, of: all }
}

/// Each received datagram `of` takes that was sent in the window: its sender and receiver, and its
/// delay.
fn delays<'a>(
    rows: &'a [Datagram],
    of: &'a Pairs,
    window: Window,
) -> impl Iterator<Item = ((NodeId, NodeId), Duration)> + 'a {
    rows.iter().filter_map(move |row| match row.event {
        DatagramEvent::Received { by, sent }
            if window.contains(sent) && from(of, row.sender) && to(of, by) =>
        {
            Some(((row.sender, by), row.t.saturating_sub(sent)))
        }
        DatagramEvent::Received { .. } | DatagramEvent::Sent { .. } => None,
    })
}

/// `pdv_s`.
fn pdv(rows: &[Datagram], of: &Pairs, window: Window) -> Vec<f64> {
    let mut by_pair: BTreeMap<(NodeId, NodeId), Vec<Duration>> = BTreeMap::new();
    for (pair, delay) in delays(rows, of, window) {
        by_pair.entry(pair).or_default().push(delay);
    }
    by_pair
        .values()
        .flat_map(|delays| {
            let lowest = delays.iter().copied().min().unwrap_or_default();
            delays
                .iter()
                .map(move |&delay| seconds(delay.saturating_sub(lowest)))
        })
        .collect()
}

/// Each sender–receiver pair `of` takes, and its arrivals in time order, those `keep` keeps.
fn arrivals(
    rows: &[Datagram],
    of: &Pairs,
    keep: impl Fn(Duration) -> bool,
) -> BTreeMap<(NodeId, NodeId), Vec<Duration>> {
    let mut by_pair: BTreeMap<(NodeId, NodeId), Vec<Duration>> = BTreeMap::new();
    for row in rows {
        if let DatagramEvent::Received { by, .. } = row.event
            && from(of, row.sender)
            && to(of, by)
            && keep(row.t)
        {
            by_pair.entry((row.sender, by)).or_default().push(row.t);
        }
    }
    for times in by_pair.values_mut() {
        times.sort_unstable();
    }
    by_pair
}

/// `gap_s`.
fn gaps(rows: &[Datagram], of: &Pairs, window: Window) -> Vec<f64> {
    arrivals(rows, of, |t| window.contains(t))
        .values()
        .flat_map(|times| times.windows(2).map(|pair| seconds(span(pair))))
        .collect()
}

/// The time between the two arrivals of `pair`.
const fn span(pair: &[Duration]) -> Duration {
    match pair {
        [first, second, ..] => second.saturating_sub(*first),
        _ => Duration::ZERO,
    }
}

/// `reroute_s`.
fn reroutes(
    rows: &[Datagram],
    of: &Pairs,
    after: EventKind,
    measured: &Measurements,
    window: Window,
) -> Vec<f64> {
    let mut events: Vec<Duration> = measured
        .events
        .iter()
        .filter(|event| event.kind == after && window.contains(event.at))
        .map(|event| event.at)
        .collect();
    events.sort_unstable();
    let by_pair = arrivals(rows, of, |_| true);
    let mut samples = Vec::new();
    for (i, &event) in events.iter().enumerate() {
        let horizon = events
            .get(i.saturating_add(1))
            .copied()
            .unwrap_or(window.end);
        for times in by_pair.values() {
            // The last arrival at or before the event, then every one until the horizon.
            let Some(last) = times.partition_point(|&t| t <= event).checked_sub(1) else {
                continue;
            };
            let until = times.partition_point(|&t| t <= horizon);
            let after_event = times.get(last..until).unwrap_or_default();
            if after_event.len() < 2 {
                samples.push(f64::INFINITY);
                continue;
            }
            let longest = after_event.windows(2).map(span).max().unwrap_or_default();
            samples.push(seconds(longest));
        }
    }
    samples
}

/// `throughput_mbps` of a datagram flow: each receiver's megabits from the senders `of` takes, in
/// each whole second of `window` from its start. Its receivers are those the flow's `pairs` give
/// those senders.
fn throughput(
    rows: &[Datagram],
    of: &Pairs,
    pairs: &BTreeSet<(NodeId, NodeId)>,
    window: Window,
) -> Vec<f64> {
    let seconds = window.end.saturating_sub(window.start).as_secs();
    let receivers: BTreeSet<NodeId> = pairs
        .iter()
        .filter(|&&(sender, receiver)| from(of, sender) && to(of, receiver))
        .map(|&(_, receiver)| receiver)
        .collect();
    let mut bytes: BTreeMap<(NodeId, u64), u64> = BTreeMap::new();
    for row in rows.iter().filter(|row| from(of, row.sender)) {
        if let DatagramEvent::Received { by, .. } = row.event
            && let Some(since) = row.t.checked_sub(window.start)
        {
            let sum = bytes.entry((by, since.as_secs())).or_default();
            *sum = sum.saturating_add(u64::from(row.bytes));
        }
    }
    receivers
        .into_iter()
        .flat_map(|node| {
            let bytes = &bytes;
            (0..seconds).map(move |second| {
                megabits(bytes.get(&(node, second)).copied().unwrap_or_default())
            })
        })
        .collect()
}

/// The sender and receiver of TCP bulk `flow`.
const fn stream_pair(flow: &Flow) -> Option<(NodeId, NodeId)> {
    match flow.traffic() {
        Traffic::Bulk {
            directed,
            load: BulkLoad::Tcp { .. },
        } => Some((directed.sender(), directed.receiver())),
        Traffic::Bulk {
            load: BulkLoad::Udp { .. },
            ..
        }
        | Traffic::Ptt { .. }
        | Traffic::Cot(_)
        | Traffic::Geochat(_)
        | Traffic::VideoSource { .. }
        | Traffic::VideoSubscribe { .. }
        | Traffic::Internet { .. }
        | Traffic::TcpTls(_)
        | Traffic::Probe(_) => None,
    }
}

/// `throughput_mbps` of a stream flow from `pair`'s sender to its receiver: each second that
/// lies in `window`.
fn stream_throughput(
    seconds: &[StreamSecond],
    of: &Pairs,
    pair: Option<(NodeId, NodeId)>,
    window: Window,
) -> Vec<f64> {
    if !pair.is_some_and(|(sender, receiver)| from(of, sender) && to(of, receiver)) {
        return Vec::new();
    }
    seconds
        .iter()
        .filter(|second| {
            second
                .t
                .checked_sub(Duration::from_secs(1))
                .is_some_and(|start| window.start <= start && second.t <= window.end)
        })
        .map(|second| megabits(second.bytes))
        .collect()
}

/// A session metric's samples.
fn session_samples(sessions: &[Session], measure: SessionMeasure, window: Window) -> Samples {
    let started = sessions.iter().filter(|s| window.contains(s.started));
    let times = |time: fn(Progress) -> Option<Duration>| {
        Samples::Trend(
            started
                .clone()
                .filter_map(|s| time(s.progress))
                .map(seconds)
                .collect(),
        )
    };
    match measure {
        SessionMeasure::Completed => {
            let (mut yes, mut all) = (0_u64, 0_u64);
            for session in started {
                all = all.saturating_add(1);
                if session.outcome == SessionOutcome::Completed {
                    yes = yes.saturating_add(1);
                }
            }
            Samples::Rate { yes, of: all }
        }
        SessionMeasure::Handshake => times(|p| p.times()[1]),
        SessionMeasure::FirstByte => times(|p| p.times()[2]),
        SessionMeasure::LastByte => times(|p| p.times()[3]),
    }
}

/// A band's second's share, of `measure`.
const fn share(second: &ChannelSecond, measure: AirtimeMeasure) -> f64 {
    match measure {
        AirtimeMeasure::Control => second.control_pct,
        AirtimeMeasure::Flood => second.flood_pct,
        AirtimeMeasure::Busy => second.busy_pct,
    }
}

/// `duration` in seconds.
const fn seconds(duration: Duration) -> f64 {
    duration.as_secs_f64()
}

/// `bytes` as megabits: exact for a second's bytes below 4 GiB (34 Gbit/s, far above a mesh's).
fn megabits(bytes: u64) -> f64 {
    f64::from(u32::try_from(bytes).unwrap_or(u32::MAX)) * 8.0 / BITS_PER_MEGABIT
}
