// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Each metric's samples (ADR-127), from what the run measured, in the assert's window
//! `[start, end)`:
//!
//! - **`delivered`:** for each datagram sent in the window, whether each of its expected
//!   receivers got it, whenever it arrived. A datagram to a node expects that node; one to a group
//!   expects every EUD of the run but its sender's (`cot`, `geochat`, and `broadcast`'s to the
//!   subnet's broadcast address) or every node but its sender (`ptt`), as the testbed sends them
//!   (ADR-121, ADR-140).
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
//!
//! Each sample is at its time in the run (ADR-135), which the report's plots draw it at: a
//! datagram's when it was sent, a gap's when the silence started, a reroute's when its event
//! started, a throughput's or an airtime share's when its second started, a session's when it
//! started.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;

use super::routes::{self, Tables};
use super::statistics::{Numbers, YesNo};
use super::{VerdictError, Window, events_in, picks, radio};
use crate::records::{
    ChannelSecond, Datagram, DatagramEvent, Destination, FlowRecords, Measurements, MetricsFile,
    Progress, Session, StreamSecond,
};
use crate::scenario::{
    AirtimeMeasure, BulkLoad, DatagramMeasure, EventKind, Flow, FlowName, FlowWindow, MetricRef,
    Pairs, RateMetric, Run, SessionMeasure, Traffic, TrendMetric,
};
use crate::units::count_f64;

/// Bits in a megabit.
const BITS_PER_MEGABIT: f64 = 1e6;

/// An assert's or a comparison's window, `of`, in `run`, which ends when the measurements do.
pub(super) fn window(of: FlowWindow, run: &Run, measured: &Measurements) -> Window {
    Window {
        start: of.start(),
        end: of.end(run.duration()).min(measured.end),
    }
}

impl MetricRef<'_> {
    /// The files of the run's `metrics/` its samples come from, each once: the records of
    /// [`Measurements`] it reads besides its flow's file and the events, which every judgement
    /// reads. Beside `numbers` and `marks`, which read them: a metric that reads another file
    /// changes both.
    #[must_use]
    pub const fn reads(self) -> &'static [MetricsFile] {
        match self {
            Self::Trend(metric) => match metric {
                TrendMetric::Datagrams { .. }
                | TrendMetric::Reroute { .. }
                | TrendMetric::Throughput(_)
                | TrendMetric::Sessions { .. } => &[],
                TrendMetric::Airtime { .. } => &[MetricsFile::Channel],
                TrendMetric::Formation { .. }
                | TrendMetric::RouteSwitch { .. }
                | TrendMetric::RouteChanges(_) => &[MetricsFile::Routes],
                TrendMetric::Peers(_) => &[MetricsFile::Interfaces, MetricsFile::Stations],
                TrendMetric::ChannelMhz { .. } | TrendMetric::ChannelMove { .. } => {
                    &[MetricsFile::Interfaces]
                }
                TrendMetric::Frames(_) | TrendMetric::CategoryAirtime(_) => {
                    &[MetricsFile::Channel, MetricsFile::Airtime]
                }
            },
            Self::Rate(metric) => match metric {
                RateMetric::Delivered(_) | RateMetric::Completed(_) => &[],
                RateMetric::Looped { .. } => &[MetricsFile::Routes],
                RateMetric::OnChannel(_) => &[MetricsFile::Interfaces],
            },
        }
    }
}

/// The samples of `metric`, of numbers, in the window `of`, an assert's or a comparison's, from
/// what `run` measured.
///
/// # Errors
/// [`VerdictError`] if `measured` lacks the records of the metric's flow, or holds other ones.
pub(super) fn numbers(
    metric: &TrendMetric,
    of: FlowWindow,
    run: &Run,
    measured: &Measurements,
) -> Result<Numbers, VerdictError> {
    let window = window(of, run, measured);
    match metric {
        TrendMetric::Datagrams { measure, of } => {
            let rows = datagrams(measured, &of.flow)?;
            Ok(Numbers::Series(match measure {
                DatagramMeasure::Delay => delays(rows, of, window)
                    .map(|(_, sent, delay)| (sent, seconds(delay)))
                    .collect(),
                DatagramMeasure::Pdv => pdv(rows, of, window),
                DatagramMeasure::Gap => gaps(rows, of, window),
            }))
        }
        TrendMetric::Reroute { of, after } => {
            let rows = datagrams(measured, &of.flow)?;
            let window = cut_to_flow(window, run, &of.flow);
            Ok(Numbers::Series(reroutes(
                rows, of, *after, measured, window,
            )))
        }
        TrendMetric::Throughput(of) => match measured.flows.get(&of.flow) {
            Some(FlowRecords::Datagrams(rows)) => {
                let window = cut_to_flow(window, run, &of.flow);
                let pairs = pairs(run, &of.flow);
                Ok(Numbers::Series(throughput(rows, of, &pairs, window)))
            }
            Some(FlowRecords::Stream(seconds)) => {
                let window = cut_to_flow(window, run, &of.flow);
                let pair = flow(run, &of.flow).and_then(stream_pair);
                Ok(Numbers::Series(stream_throughput(
                    seconds, of, pair, window,
                )))
            }
            Some(FlowRecords::Sessions(_)) => Err(VerdictError::OtherRecords(of.flow.clone())),
            None => Err(VerdictError::NoRecords(of.flow.clone())),
        },
        TrendMetric::Sessions { measure, flow } => {
            Ok(session_times(sessions(measured, flow)?, *measure, window))
        }
        TrendMetric::Airtime { measure, band } => Ok(Numbers::Series(
            measured
                .channel
                .iter()
                .filter(|second| window.contains(second.t))
                .filter(|second| picks(*band, second.band))
                .map(|second| (second.t, share(second, *measure)))
                .collect(),
        )),
        TrendMetric::Formation { node } => Ok(Numbers::Values(routes::formation(
            &Tables::of(&measured.routes),
            &run.nodes().keys().copied().collect(),
            *node,
            window,
        ))),
        TrendMetric::RouteSwitch { routes, after } => Ok(Numbers::Series(routes::route_switch(
            &Tables::of(&measured.routes),
            &measured.events,
            *after,
            *routes,
            window,
        ))),
        TrendMetric::RouteChanges(routes) => Ok(Numbers::Values(routes::route_changes(
            &Tables::of(&measured.routes),
            *routes,
            window,
        ))),
        TrendMetric::Peers(of) => Ok(Numbers::Series(radio::peers(
            &measured.interfaces,
            &measured.stations,
            *of,
            window,
        ))),
        TrendMetric::ChannelMhz { node, band } => Ok(Numbers::Series(radio::channel_mhz(
            &measured.interfaces,
            *node,
            *band,
            window,
        ))),
        TrendMetric::ChannelMove { node } => Ok(Numbers::Series(radio::channel_move(
            &measured.interfaces,
            &measured.events,
            *node,
            window,
        ))),
        TrendMetric::Frames(of) => Ok(Numbers::Series(radio::frames(
            &measured.airtime,
            &measured.channel,
            *of,
            window,
        ))),
        TrendMetric::CategoryAirtime(of) => Ok(Numbers::Series(radio::airtime_pct(
            &measured.airtime,
            &measured.channel,
            *of,
            window,
        ))),
    }
}

/// The samples of `metric`, of yes or no, in the window `of`, an assert's or a comparison's, from
/// what `run` measured.
///
/// # Errors
/// [`VerdictError`] if `measured` lacks the records of the metric's flow, or holds other ones.
pub(super) fn marks(
    metric: &RateMetric,
    of: FlowWindow,
    run: &Run,
    measured: &Measurements,
) -> Result<YesNo, VerdictError> {
    let window = window(of, run, measured);
    match metric {
        RateMetric::Delivered(of) => {
            let rows = datagrams(measured, &of.flow)?;
            Ok(delivered(rows, of, &pairs(run, &of.flow), window))
        }
        RateMetric::Completed(flow) => Ok(YesNo(
            sessions(measured, flow)?
                .iter()
                .filter(|session| window.contains(session.started))
                .map(|session| (session.started, session.end.is_completed()))
                .collect(),
        )),
        RateMetric::Looped { originator } => Ok(routes::looped(
            &Tables::of(&measured.routes),
            &run.nodes().keys().copied().collect(),
            *originator,
            window,
        )),
        RateMetric::OnChannel(of) => Ok(radio::on_channel(&measured.interfaces, *of, window)),
    }
}

/// The sessions of session flow `flow`.
fn sessions<'m>(
    measured: &'m Measurements,
    flow: &FlowName,
) -> Result<&'m [Session], VerdictError> {
    match measured.flows.get(flow) {
        Some(FlowRecords::Sessions(sessions)) => Ok(sessions),
        Some(FlowRecords::Datagrams(_) | FlowRecords::Stream(_)) => {
            Err(VerdictError::OtherRecords(flow.clone()))
        }
        None => Err(VerdictError::NoRecords(flow.clone())),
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
/// other member of its group, which is every EUD of the run for SA, chat and broadcasts and every
/// node for PTT (ADR-121, ADR-140); none for a flow of another kind.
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
        Some(Traffic::Cot(reports) | Traffic::Geochat(reports) | Traffic::Broadcast(reports)) => {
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
    picks(of.sender, node)
}

/// Whether `node` is the receiver `of` takes, or it takes every receiver.
fn to(of: &Pairs, node: NodeId) -> bool {
    picks(of.receiver, node)
}

/// `delivered`: a datagram to a node expects that node, one to the group every receiver the
/// flow's `pairs` give its sender.
fn delivered(
    rows: &[Datagram],
    of: &Pairs,
    pairs: &BTreeSet<(NodeId, NodeId)>,
    window: Window,
) -> YesNo {
    let got: BTreeSet<(NodeId, u64, NodeId)> = rows
        .iter()
        .filter_map(|row| match row.event {
            DatagramEvent::Received { by, .. } => Some((row.sender, row.seq, by)),
            DatagramEvent::Sent { .. } => None,
        })
        .collect();
    let mut marks = Vec::new();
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
            marks.push((row.t, got.contains(&(row.sender, row.seq, receiver))));
        }
    }
    YesNo(marks)
}

/// Each received datagram `of` takes that was sent in the window: its sender and receiver, when it
/// was sent, and its delay.
fn delays<'a>(
    rows: &'a [Datagram],
    of: &'a Pairs,
    window: Window,
) -> impl Iterator<Item = ((NodeId, NodeId), Duration, Duration)> + 'a {
    rows.iter().filter_map(move |row| match row.event {
        DatagramEvent::Received { by, sent }
            if window.contains(sent) && from(of, row.sender) && to(of, by) =>
        {
            Some(((row.sender, by), sent, row.t.saturating_sub(sent)))
        }
        DatagramEvent::Received { .. } | DatagramEvent::Sent { .. } => None,
    })
}

/// `pdv_s`, each at its datagram's sending.
fn pdv(rows: &[Datagram], of: &Pairs, window: Window) -> Vec<(Duration, f64)> {
    let mut by_pair: BTreeMap<(NodeId, NodeId), Vec<(Duration, Duration)>> = BTreeMap::new();
    for (pair, sent, delay) in delays(rows, of, window) {
        by_pair.entry(pair).or_default().push((sent, delay));
    }
    by_pair
        .values()
        .flat_map(|delays| {
            let lowest = delays.iter().map(|&(_, d)| d).min().unwrap_or_default();
            delays
                .iter()
                .map(move |&(sent, delay)| (sent, seconds(delay.saturating_sub(lowest))))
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

/// `gap_s`, each at its silence's start.
fn gaps(rows: &[Datagram], of: &Pairs, window: Window) -> Vec<(Duration, f64)> {
    arrivals(rows, of, |t| window.contains(t))
        .values()
        .flat_map(|times| {
            times
                .windows(2)
                .filter_map(|pair| pair.first().map(|&start| (start, seconds(span(pair)))))
        })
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
) -> Vec<(Duration, f64)> {
    let by_pair = arrivals(rows, of, |_| true);
    let mut samples = Vec::new();
    for (event, horizon) in events_in(&measured.events, window, after, |_| ()) {
        for times in by_pair.values() {
            // The last arrival at or before the event, then every one until the horizon.
            let Some(last) = times.partition_point(|&t| t <= event.at).checked_sub(1) else {
                continue;
            };
            let until = times.partition_point(|&t| t <= horizon);
            let after_event = times.get(last..until).unwrap_or_default();
            if after_event.len() < 2 {
                samples.push((event.at, f64::INFINITY));
                continue;
            }
            let longest = after_event.windows(2).map(span).max().unwrap_or_default();
            samples.push((event.at, seconds(longest)));
        }
    }
    samples
}

/// `throughput_mbps` of a datagram flow: each receiver's megabits from the senders `of` takes, in
/// each whole second of `window` from its start, at the second's start. Its receivers are those
/// the flow's `pairs` give those senders.
fn throughput(
    rows: &[Datagram],
    of: &Pairs,
    pairs: &BTreeSet<(NodeId, NodeId)>,
    window: Window,
) -> Vec<(Duration, f64)> {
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
                let at = window.start.saturating_add(Duration::from_secs(second));
                let sum = bytes.get(&(node, second)).copied().unwrap_or_default();
                (at, megabits(sum))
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
        | Traffic::Broadcast(_)
        | Traffic::VideoSource { .. }
        | Traffic::VideoSubscribe { .. }
        | Traffic::Internet { .. }
        | Traffic::TcpTls(_)
        | Traffic::Probe(_) => None,
    }
}

/// `throughput_mbps` of a stream flow from `pair`'s sender to its receiver: each second that
/// lies in `window`, at its start.
fn stream_throughput(
    seconds: &[StreamSecond],
    of: &Pairs,
    pair: Option<(NodeId, NodeId)>,
    window: Window,
) -> Vec<(Duration, f64)> {
    if !pair.is_some_and(|(sender, receiver)| from(of, sender) && to(of, receiver)) {
        return Vec::new();
    }
    seconds
        .iter()
        .filter_map(|second| {
            let start = second.t.checked_sub(Duration::from_secs(1))?;
            (window.start <= start && second.t <= window.end)
                .then(|| (start, megabits(second.bytes)))
        })
        .collect()
}

/// A session metric's samples: each session's time of `measure`, if it got there.
fn session_times(sessions: &[Session], measure: SessionMeasure, window: Window) -> Numbers {
    let time: fn(Progress) -> Option<Duration> = match measure {
        SessionMeasure::Handshake => |p| p.times()[1],
        SessionMeasure::FirstByte => |p| p.times()[2],
        SessionMeasure::LastByte => |p| p.times()[3],
    };
    Numbers::Series(
        sessions
            .iter()
            .filter(|s| window.contains(s.started))
            .filter_map(|s| time(s.end.progress()).map(|time| (s.started, seconds(time))))
            .collect(),
    )
}

/// A band's second's share, of `measure`.
const fn share(second: &ChannelSecond, measure: AirtimeMeasure) -> f64 {
    match measure {
        AirtimeMeasure::Control => second.control_pct,
        AirtimeMeasure::Flood => second.flood_pct,
        AirtimeMeasure::Busy => second.busy_pct,
    }
    .get()
}

/// `duration` in seconds.
const fn seconds(duration: Duration) -> f64 {
    duration.as_secs_f64()
}

/// `bytes` as megabits.
const fn megabits(bytes: u64) -> f64 {
    count_f64(bytes) * 8.0 / BITS_PER_MEGABIT
}

#[cfg(test)]
mod tests;
