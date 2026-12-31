// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the link, channel and airtime-category metrics on hand-made rows, worked out by hand.

use skein_common::radio::Band::{Mesh5, Mesh24};
use skein_common::radio::Khz;
use skein_common::testing::{node_id, secs};

use super::*;
use crate::ids::Link;
use crate::records::AirtimeCategory;
use crate::testing::percent;
use crate::verdict::test_support::{NONE, rate, window};

/// Node `node`'s interface on `band`, dumped at `t` s, on `mhz` or on no channel.
fn interface(t: f64, node: u8, band: Band, mhz: Option<u32>) -> InterfaceSample {
    InterfaceSample {
        t: secs(t),
        node: node_id(node),
        band,
        frequency: mhz.map(Khz::from_mhz),
    }
}

/// A station of node `node`'s interface on `band`, dumped at `t` s.
fn station(t: f64, node: u8, band: Band, plink: Option<PeerLink>) -> StationSample {
    StationSample {
        t: secs(t),
        node: node_id(node),
        band,
        plink,
    }
}

const EVERY_INTERFACE: Interfaces = Interfaces {
    node: None,
    band: None,
};

// The metrics' values, without their times, which `each_sample_is_at_its_dumps_events_or_seconds_time`
// tests.

fn values(samples: Vec<(Duration, f64)>) -> Vec<f64> {
    samples.into_iter().map(|(_, value)| value).collect()
}

fn peers(
    interfaces: &[InterfaceSample],
    stations: &[StationSample],
    of: Interfaces,
    window: Window,
) -> Vec<f64> {
    values(super::peers(interfaces, stations, of, window))
}

fn channel_mhz(
    interfaces: &[InterfaceSample],
    node: Option<NodeId>,
    band: Band,
    window: Window,
) -> Vec<f64> {
    values(super::channel_mhz(interfaces, node, band, window))
}

fn channel_move(
    interfaces: &[InterfaceSample],
    events: &[PlayedEvent],
    node: Option<NodeId>,
    window: Window,
) -> Vec<f64> {
    values(super::channel_move(interfaces, events, node, window))
}

fn frames(
    airtime: &[AirtimeSample],
    channel: &[ChannelSecond],
    of: OfCategory,
    window: Window,
) -> Vec<f64> {
    values(super::frames(airtime, channel, of, window))
}

fn airtime_pct(
    airtime: &[AirtimeSample],
    channel: &[ChannelSecond],
    of: OfCategory,
    window: Window,
) -> Vec<f64> {
    values(super::airtime_pct(airtime, channel, of, window))
}

/// A rate's yes, of all its samples.
#[test]
fn peers_are_the_established_stations_of_the_dump_after_each_interfaces() {
    let interfaces = [
        interface(1.0, 1, Mesh24, Some(2412)),
        interface(2.0, 1, Mesh24, Some(2412)),
        interface(3.0, 1, Mesh24, Some(2412)),
        interface(1.0, 1, Mesh5, None),
        interface(1.0, 4, Mesh24, Some(2412)),
    ];
    let stations = [
        // Node 1's mesh24 at 1 s: two established, one opening; at 2 s none; at 3 s one.
        station(1.01, 1, Mesh24, Some(PeerLink::Established)),
        station(1.01, 1, Mesh24, Some(PeerLink::Established)),
        station(1.01, 1, Mesh24, Some(PeerLink::OpenSent)),
        station(3.01, 1, Mesh24, Some(PeerLink::Established)),
        station(3.01, 1, Mesh24, None),
        // Node 4's.
        station(1.02, 4, Mesh24, Some(PeerLink::Established)),
    ];
    let peers = |of, window| peers(&interfaces, &stations, of, window);
    assert_eq!(
        peers(EVERY_INTERFACE, window(0.0, 60.0)),
        [2.0, 0.0, 1.0, 0.0, 1.0],
        "node 1's mesh24, its mesh5 without stations, node 4's mesh24"
    );
    let node_1_mesh24 = Interfaces {
        node: Some(node_id(1)),
        band: Some(Mesh24),
    };
    assert_eq!(peers(node_1_mesh24, window(1.5, 60.0)), [0.0, 1.0]);
    assert_eq!(peers(node_1_mesh24, window(60.0, 120.0)), NONE, "no dump");
}

#[test]
fn an_interface_is_on_a_channel_at_each_dump_that_gives_one() {
    let interfaces = [
        interface(1.0, 1, Mesh5, None),
        interface(2.0, 1, Mesh5, Some(5500)),
        interface(3.0, 1, Mesh5, Some(5500)),
        interface(2.0, 4, Mesh5, Some(5500)),
        interface(2.0, 4, Mesh24, Some(2412)),
    ];
    let mesh5 = Interfaces {
        node: None,
        band: Some(Mesh5),
    };
    assert_eq!(
        rate(&on_channel(&interfaces, mesh5, window(0.0, 60.0))),
        (3, 4)
    );
    assert_eq!(
        rate(&on_channel(&interfaces, EVERY_INTERFACE, window(1.5, 60.0))),
        (4, 4)
    );
    assert_eq!(
        channel_mhz(&interfaces, None, Mesh5, window(0.0, 60.0)),
        [5500.0, 5500.0, 5500.0],
        "only the dumps on a channel"
    );
    assert_eq!(
        channel_mhz(&interfaces, Some(node_id(4)), Mesh24, window(0.0, 60.0)),
        [2412.0]
    );
}

#[test]
fn a_channel_off_a_whole_mhz_is_its_mhz_to_the_khz() {
    let off_the_mhz = InterfaceSample {
        frequency: Some(Khz::from_khz(2_412_500)),
        ..interface(1.0, 1, Mesh24, None)
    };
    assert_eq!(
        channel_mhz(&[off_the_mhz], None, Mesh24, window(0.0, 60.0)),
        [2412.5]
    );
}

fn radar(at: f64, node: u8) -> PlayedEvent {
    PlayedEvent {
        at: secs(at),
        kind: EventKind::Radar,
        on: Acted::Node(node_id(node)),
        band: Some(Mesh5),
    }
}

#[test]
fn a_radars_node_moves_at_its_first_dump_on_another_channel_or_none() {
    let interfaces = [
        // Node 4 on 5660 MHz, then on 5500 MHz 3 s after the radar at 100 s.
        interface(99.5, 4, Mesh5, Some(5660)),
        interface(100.5, 4, Mesh5, Some(5660)),
        interface(101.5, 4, Mesh5, Some(5660)),
        interface(103.0, 4, Mesh5, Some(5500)),
        // Its mesh24 is not its mesh5.
        interface(101.0, 4, Mesh24, Some(2437)),
        // Node 1 on no channel 2 s after the radar at 200 s; on no channel at the one at 300 s, so
        // no sample; never off its channel after the one at 400 s.
        interface(199.0, 1, Mesh5, Some(5500)),
        interface(202.0, 1, Mesh5, None),
        interface(299.0, 1, Mesh5, None),
        interface(399.0, 1, Mesh5, Some(5500)),
        interface(401.0, 1, Mesh5, Some(5500)),
    ];
    let radars = [
        radar(100.0, 4),
        radar(200.0, 1),
        radar(300.0, 1),
        radar(400.0, 1),
    ];
    let moves = |node, window| channel_move(&interfaces, &radars, node, window);
    assert_eq!(moves(None, window(0.0, 1000.0)), [3.0, 2.0, f64::INFINITY]);
    assert_eq!(moves(Some(node_id(4)), window(0.0, 1000.0)), [3.0]);
    assert_eq!(
        moves(Some(node_id(4)), window(0.0, 102.0)),
        [f64::INFINITY],
        "the window ends before the move"
    );
    // The next radar on the node ends the search.
    let twice = [radar(100.0, 4), radar(102.0, 4)];
    assert_eq!(
        channel_move(&interfaces, &twice, None, window(0.0, 1000.0)),
        [f64::INFINITY, 1.0]
    );
    // Other events are no radars.
    let cut = [PlayedEvent {
        at: secs(100.0),
        kind: EventKind::LinkCut,
        on: Acted::Link(Link::new(node_id(1), node_id(4)).expect("two nodes")),
        band: None,
    }];
    assert_eq!(
        channel_move(&interfaces, &cut, None, window(0.0, 1000.0)),
        NONE
    );
}

fn second(t: u64, band: Band) -> ChannelSecond {
    ChannelSecond {
        t: Duration::from_secs(t),
        band,
        busy_pct: percent(0.0),
        control_pct: percent(0.0),
        flood_pct: percent(0.0),
    }
}

fn sent(
    t: u64,
    band: Band,
    node: Option<u8>,
    category: AirtimeCategory,
    frames: u64,
    us: u64,
) -> AirtimeSample {
    AirtimeSample {
        t: Duration::from_secs(t),
        band,
        node: node.map(node_id),
        category,
        frames,
        airtime: Duration::from_micros(us),
    }
}

#[test]
fn a_categorys_frames_and_airtime_count_each_band_second_and_zero_without_any() {
    let channel = [
        second(1, Mesh24),
        second(1, Mesh5),
        second(2, Mesh24),
        second(2, Mesh5),
    ];
    let airtime = [
        sent(1, Mesh24, Some(1), AirtimeCategory::Fragment, 3, 1_500),
        sent(1, Mesh24, Some(4), AirtimeCategory::Fragment, 1, 500),
        sent(1, Mesh24, None, AirtimeCategory::Fragment, 2, 250),
        sent(2, Mesh5, Some(1), AirtimeCategory::Fragment, 5, 12_345),
        sent(2, Mesh5, Some(1), AirtimeCategory::Data, 100, 500_000),
    ];
    let of = |category, node: Option<u8>, band| OfCategory {
        category,
        node: node.map(node_id),
        band,
    };
    let fragments = of(AirtimeCategory::Fragment, None, None);
    assert_eq!(
        frames(&airtime, &channel, fragments, window(0.0, 60.0)),
        [6.0, 0.0, 0.0, 5.0],
        "each band-second, the address of no node's included"
    );
    assert_eq!(
        frames(
            &airtime,
            &channel,
            of(AirtimeCategory::Fragment, Some(1), None),
            window(0.0, 60.0)
        ),
        [3.0, 0.0, 0.0, 5.0]
    );
    assert_eq!(
        frames(
            &airtime,
            &channel,
            of(AirtimeCategory::Fragment, None, Some(Mesh24)),
            window(1.5, 60.0)
        ),
        [0.0]
    );
    assert_eq!(
        airtime_pct(&airtime, &channel, fragments, window(0.0, 60.0)),
        [0.225, 0.0, 0.0, 1.2345],
        "to the µs"
    );
    assert_eq!(
        airtime_pct(
            &airtime,
            &channel,
            of(AirtimeCategory::Data, None, Some(Mesh5)),
            window(0.0, 60.0)
        ),
        [0.0, 50.0]
    );
    assert_eq!(
        frames(&airtime, &channel, fragments, window(60.0, 120.0)),
        NONE,
        "no second of channel.csv"
    );
}

#[test]
fn each_sample_is_at_its_dumps_events_or_seconds_time() {
    let interfaces = [
        interface(1.0, 1, Mesh5, Some(5660)),
        interface(2.5, 1, Mesh5, None),
    ];
    let stations = [station(1.01, 1, Mesh5, Some(PeerLink::Established))];
    let at = |s: f64| secs(s);
    assert_eq!(
        super::peers(&interfaces, &stations, EVERY_INTERFACE, window(0.0, 60.0)),
        [(at(1.0), 1.0), (at(2.5), 0.0)]
    );
    assert_eq!(
        on_channel(&interfaces, EVERY_INTERFACE, window(0.0, 60.0)),
        Samples::Rate(vec![(at(1.0), true), (at(2.5), false)])
    );
    assert_eq!(
        super::channel_mhz(&interfaces, None, Mesh5, window(0.0, 60.0)),
        [(at(1.0), 5660.0)]
    );
    assert_eq!(
        super::channel_move(&interfaces, &[radar(2.0, 1)], None, window(0.0, 60.0)),
        [(at(2.0), 0.5)],
        "at the radar's start"
    );
    let channel = [second(3, Mesh24)];
    let of = OfCategory {
        category: AirtimeCategory::Flood,
        node: None,
        band: None,
    };
    assert_eq!(
        super::frames(&[], &channel, of, window(0.0, 60.0)),
        [(Duration::from_secs(3), 0.0)],
        "at the second's start"
    );
}

#[test]
fn a_radar_on_another_node_does_not_end_the_search() {
    // Node 4 on 5660 MHz, then on 5500 MHz 3 s after its radar at 100 s.
    let interfaces = [
        interface(99.5, 4, Mesh5, Some(5660)),
        interface(100.5, 4, Mesh5, Some(5660)),
        interface(103.0, 4, Mesh5, Some(5500)),
    ];
    // Node 1's radar comes before the move; node 1 has no dump, so it gives no sample.
    let radars = [radar(100.0, 4), radar(101.0, 1)];
    assert_eq!(
        channel_move(&interfaces, &radars, None, window(0.0, 1000.0)),
        [3.0]
    );
}
