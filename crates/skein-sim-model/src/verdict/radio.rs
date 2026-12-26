// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The link, channel and airtime-category metrics' samples (ADR-134), each within the assert's
//! window `[start, end)`.
//!
//! From each node's dumps of its mesh interfaces (`interfaces.csv`), and of each interface's
//! stations after it (`stations.csv`), one a second; a node that is off or booting has no
//! interface, and gives no sample:
//! - **`peers`:** per interface dump, the established peers among the stations its node's next
//!   dump of that interface's stations gave: those up to its next interface dump.
//! - **`on_channel`:** per interface dump, whether it is on a channel.
//! - **`channel_mhz`:** per interface dump on a channel, its primary channel's centre.
//! - **`channel_move_s`:** for each radar in the window, if its node's `mesh5` was on a channel at
//!   its last dump before it, the time from the radar's start to the first dump on another or on
//!   none, until the next radar on that node or the window's end; infinite if none is (EN 301
//!   893's Channel Move Time, T24). A missing dump is no move.
//!
//! From each band's seconds (`channel.csv`) and the frames of each category by transmitter in
//! them (`airtime.csv`, which has rows only for frames sent):
//! - **`frames`:** per band-second, the category's frames, 0 in a second without any.
//! - **`airtime_pct`:** per band-second, the category's airtime, in percent of the second.

use std::collections::BTreeMap;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::regulatory::Band;

use super::samples::Window;
use super::statistics::Samples;
use crate::records::{
    Acted, AirtimeSample, ChannelSecond, InterfaceSample, PeerLink, PlayedEvent, StationSample,
};
use crate::scenario::{EventKind, Interfaces, OfCategory};

/// µs in a percent of a second.
const MICROS_PER_PERCENT: f64 = 10_000.0;
/// kHz in a MHz, `channel_mhz`'s unit: the quotient is exact for a whole MHz, as nl80211 gives.
const KHZ_PER_MHZ: f64 = 1000.0;

/// The interface dumps `of` takes in `window`, each with its node's next dump of that interface.
fn dumps(
    interfaces: &[InterfaceSample],
    of: Interfaces,
    window: Window,
) -> impl Iterator<Item = (&InterfaceSample, Option<Duration>)> + '_ {
    let mut by_interface: BTreeMap<(NodeId, Band), Vec<&InterfaceSample>> = BTreeMap::new();
    for sample in interfaces {
        if of.node.is_none_or(|node| node == sample.node)
            && of.band.is_none_or(|band| band == sample.band)
        {
            by_interface
                .entry((sample.node, sample.band))
                .or_default()
                .push(sample);
        }
    }
    by_interface.into_values().flat_map(move |mut samples| {
        samples.sort_by_key(|sample| sample.t);
        let next: Vec<Option<Duration>> = samples
            .iter()
            .skip(1)
            .map(|sample| Some(sample.t))
            .chain([None])
            .collect();
        samples
            .into_iter()
            .zip(next)
            .filter(move |(sample, _)| window.contains(sample.t))
    })
}

/// `peers` of `of`.
pub(super) fn peers(
    interfaces: &[InterfaceSample],
    stations: &[StationSample],
    of: Interfaces,
    window: Window,
) -> Vec<(Duration, f64)> {
    // Each interface's established peers, by the time their dump answered.
    let mut established: BTreeMap<(NodeId, Band), BTreeMap<Duration, u32>> = BTreeMap::new();
    for station in stations {
        let count = established
            .entry((station.node, station.band))
            .or_default()
            .entry(station.t)
            .or_default();
        if station.plink == Some(PeerLink::Established) {
            *count = count.saturating_add(1);
        }
    }
    dumps(interfaces, of, window)
        .map(|(dump, next)| {
            let peers: u32 =
                established
                    .get(&(dump.node, dump.band))
                    .map_or(0, |counts| match next {
                        Some(next) => counts.range(dump.t..next).map(|(_, &n)| n).sum(),
                        None => counts.range(dump.t..).map(|(_, &n)| n).sum(),
                    });
            (dump.t, f64::from(peers))
        })
        .collect()
}

/// `on_channel` of `of`.
pub(super) fn on_channel(
    interfaces: &[InterfaceSample],
    of: Interfaces,
    window: Window,
) -> Samples {
    Samples::Rate(
        dumps(interfaces, of, window)
            .map(|(dump, _)| (dump.t, dump.frequency.is_some()))
            .collect(),
    )
}

/// `channel_mhz` of `node`'s interface on `band`, or every node's.
pub(super) fn channel_mhz(
    interfaces: &[InterfaceSample],
    node: Option<NodeId>,
    band: Band,
    window: Window,
) -> Vec<(Duration, f64)> {
    let of = Interfaces {
        node,
        band: Some(band),
    };
    dumps(interfaces, of, window)
        .filter_map(|(dump, _)| {
            dump.frequency
                .map(|khz| (dump.t, f64::from(khz.as_khz()) / KHZ_PER_MHZ))
        })
        .collect()
}

/// `channel_move_s` after each radar among `events` on `node`, or on every node.
pub(super) fn channel_move(
    interfaces: &[InterfaceSample],
    events: &[PlayedEvent],
    node: Option<NodeId>,
    window: Window,
) -> Vec<(Duration, f64)> {
    // A radar is on its node's mesh5 (08 §2.4).
    let mut radars: Vec<(Duration, NodeId)> = events
        .iter()
        .filter(|event| event.kind == EventKind::Radar && window.contains(event.at))
        .filter_map(|event| match event.on {
            Acted::Node(on) if node.is_none_or(|only| only == on) => Some((event.at, on)),
            Acted::Node(_) | Acted::Link(_) => None,
        })
        .collect();
    radars.sort_unstable();
    let mesh5 = |on: NodeId| {
        let mut samples: Vec<&InterfaceSample> = interfaces
            .iter()
            .filter(|sample| sample.node == on && sample.band == Band::Mesh5)
            .collect();
        samples.sort_by_key(|sample| sample.t);
        samples
    };
    let mut moves = Vec::new();
    for (i, &(at, on)) in radars.iter().enumerate() {
        let horizon = radars
            .iter()
            .skip(i.saturating_add(1))
            .find(|&&(_, next)| next == on)
            .map_or(window.end, |&(next, _)| next);
        let samples = mesh5(on);
        let Some(channel) = samples
            .iter()
            .rev()
            .find(|sample| sample.t <= at)
            .and_then(|sample| sample.frequency)
        else {
            continue;
        };
        let off = samples
            .iter()
            .filter(|sample| at < sample.t && sample.t < horizon)
            .find(|sample| sample.frequency != Some(channel));
        let value = off.map_or(f64::INFINITY, |sample| {
            sample.t.saturating_sub(at).as_secs_f64()
        });
        moves.push((at, value));
    }
    moves
}

/// Each band-second of `channel` that `of` takes in `window`, at its start, with the frames and
/// airtime of its category in it: 0 in a second without any.
fn category_seconds(
    airtime: &[AirtimeSample],
    channel: &[ChannelSecond],
    of: OfCategory,
    window: Window,
) -> Vec<(Duration, u64, Duration)> {
    let mut sent: BTreeMap<(Band, Duration), (u64, Duration)> = BTreeMap::new();
    for sample in airtime {
        if sample.category == of.category && of.node.is_none_or(|node| sample.node == Some(node)) {
            let (frames, time) = sent.entry((sample.band, sample.t)).or_default();
            *frames = frames.saturating_add(sample.frames);
            *time = time.saturating_add(sample.airtime);
        }
    }
    channel
        .iter()
        .filter(|second| window.contains(second.t))
        .filter(|second| of.band.is_none_or(|band| band == second.band))
        .map(|second| {
            let (frames, time) = sent
                .get(&(second.band, second.t))
                .copied()
                .unwrap_or_default();
            (second.t, frames, time)
        })
        .collect()
}

/// `frames` of `of`.
pub(super) fn frames(
    airtime: &[AirtimeSample],
    channel: &[ChannelSecond],
    of: OfCategory,
    window: Window,
) -> Vec<(Duration, f64)> {
    category_seconds(airtime, channel, of, window)
        .into_iter()
        .map(|(t, frames, _)| (t, f64::from(u32::try_from(frames).unwrap_or(u32::MAX))))
        .collect()
}

/// `airtime_pct` of `of`: exact to the µs, as `channel.csv`'s shares.
pub(super) fn airtime_pct(
    airtime: &[AirtimeSample],
    channel: &[ChannelSecond],
    of: OfCategory,
    window: Window,
) -> Vec<(Duration, f64)> {
    category_seconds(airtime, channel, of, window)
        .into_iter()
        .map(|(t, _, time)| {
            let micros = u32::try_from(time.as_micros()).unwrap_or(u32::MAX);
            (t, f64::from(micros) / MICROS_PER_PERCENT)
        })
        .collect()
}

#[cfg(test)]
mod tests;
