// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the files each metric reads: what [`MetricRef::reads`] names is what its samples come
//! from, no more and no less.

use std::collections::BTreeMap;
use std::time::Duration;

use rstest::rstest;
use skein_common::radio::{Band, Khz, PeerLink};
use skein_common::testing::{ms, node_id};
use strum::VariantArray;

use super::*;
use crate::ids::Link;
use crate::records::{
    AirtimeCategory, AirtimeSample, Answered, InterfaceSample, RouteSample, SessionEnd,
    StationSample,
};
use crate::scenario::{Acted, Assert, Scenario};
use crate::testing::{flow_name, percent, played, static_node};
use crate::verdict::test_support::Samples;

/// A run of nodes 1 and 3 with EUDs and 2 without, with a probe, a TCP bulk flow and TLS sessions
/// from 1 to 3, and one assert of `fields`, the fields of an `[[assert]]` table but its
/// thresholds.
fn run(fields: &str) -> Run {
    let node = |n: u8, eud: &str| static_node(n, f64::from(n) * 100.0) + eud;
    let text = format!(
        "name = \"reads\"\nduration_s = 60\nseed = 1\n{}{}{}\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 3\nstart_s = 10\n\
         duration_s = 20\n\
         [[traffic]]\nkind = \"bulk\"\nname = \"s\"\nfrom = 1\nto = 3\nstart_s = 10\n\
         duration_s = 5\n\
         [[traffic]]\nkind = \"tcp_tls\"\nname = \"t\"\nfrom = 1\nto = 3\nevery_s = 5\n\
         size_b = 16384\n\
         [[assert]]\n{fields}\nthresholds = [\"count >= 0\"]\n",
        node(1, "eud = { attached = true }\n"),
        node(2, ""),
        node(3, "eud = { attached = true }\n"),
    );
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run()
}

/// Each flow's rows: two datagrams of the probe that arrived, a second of the bulk flow and a
/// completed session.
fn flows() -> BTreeMap<FlowName, FlowRecords> {
    let datagram = |t: u64, seq: u64, event| Datagram {
        t: ms(t),
        event,
        sender: node_id(1),
        seq,
        bytes: 1250,
    };
    let sent = DatagramEvent::Sent {
        to: Destination::Node(node_id(3)),
    };
    let got = |at: u64| DatagramEvent::Received {
        by: node_id(3),
        sent: ms(at),
    };
    BTreeMap::from([
        (
            flow_name("p"),
            FlowRecords::Datagrams(vec![
                datagram(10_000, 0, sent),
                datagram(10_050, 0, got(10_000)),
                datagram(12_000, 1, sent),
                datagram(12_500, 1, got(12_000)),
            ]),
        ),
        (
            flow_name("s"),
            FlowRecords::Stream(vec![StreamSecond {
                t: Duration::from_secs(11),
                bytes: 125_000,
            }]),
        ),
        (
            flow_name("t"),
            FlowRecords::Sessions(vec![Session {
                number: 0,
                started: Duration::from_secs(10),
                end: SessionEnd::Completed(Answered {
                    connect: ms(10),
                    handshake: ms(30),
                    first_byte: ms(50),
                    last_byte: ms(250),
                }),
                bytes: 16_384,
                mss: Some(1448),
            }]),
        ),
    ])
}

/// Records in every file, each of which some metric's samples change with: the flows' rows, the
/// routes as nodes 1 to 3 dump them around a cut of link 1–3 at 10 s, node 3's `mesh5` moving
/// from 5660 MHz to 5500 MHz after a radar at 2.5 s with a peer at each dump, node 1's on no
/// channel, and each band's first second with node 1's fragments on `mesh24`.
fn measured() -> Measurements {
    let route = |t: u64, node: u8, originator: u8, next_hop: u8| RouteSample {
        t: Duration::from_secs(t),
        node: node_id(node),
        originator: node_id(originator),
        next_hop: node_id(next_hop),
        band: Band::Mesh24,
    };
    let interface = |t: u64, node: u8, mhz: Option<u32>| InterfaceSample {
        t: ms(t),
        node: node_id(node),
        band: Band::Mesh5,
        frequency: mhz.map(Khz::from_mhz),
    };
    let established = |t: u64| StationSample {
        t: ms(t),
        node: node_id(3),
        band: Band::Mesh5,
        plink: Some(PeerLink::Established),
    };
    let second = |band| ChannelSecond {
        t: Duration::from_secs(1),
        band,
        busy_pct: percent(40.0),
        control_pct: percent(4.0),
        flood_pct: percent(1.0),
    };
    Measurements {
        end: Duration::from_secs(60),
        flows: flows(),
        channel: vec![second(Band::Mesh24), second(Band::Mesh5)],
        routes: vec![
            route(1, 1, 2, 2),
            route(1, 1, 3, 3),
            route(1, 2, 1, 1),
            route(1, 2, 3, 3),
            route(1, 3, 2, 2),
            route(2, 3, 1, 2),
            route(2, 3, 2, 2),
            route(9, 1, 3, 3),
            route(13, 1, 3, 2),
            route(14, 1, 3, 3),
        ],
        interfaces: vec![
            interface(2_000, 3, Some(5660)),
            interface(4_500, 3, Some(5500)),
            interface(5_000, 3, Some(5500)),
            interface(2_000, 1, None),
        ],
        stations: vec![established(2_010), established(4_510), established(5_010)],
        airtime: vec![AirtimeSample {
            t: Duration::from_secs(1),
            band: Band::Mesh24,
            node: Some(node_id(1)),
            category: AirtimeCategory::Fragment,
            frames: 4,
            airtime: Duration::from_micros(1_000),
        }],
        events: vec![
            played(
                ms(2_500),
                EventKind::Radar,
                Acted::Node(node_id(3)),
                Some(Band::Mesh5),
            ),
            played(
                Duration::from_secs(10),
                EventKind::LinkCut,
                Acted::Link(Link::new(node_id(1), node_id(3)).expect("two nodes")),
                None,
            ),
        ],
    }
}

/// What `all` holds of the flows and the events, and of the files of `metrics/` only `files`.
fn only(all: &Measurements, files: &[MetricsFile]) -> Measurements {
    let mut measured = Measurements {
        end: all.end,
        flows: all.flows.clone(),
        events: all.events.clone(),
        ..Measurements::default()
    };
    for file in files {
        match file {
            MetricsFile::Channel => measured.channel.clone_from(&all.channel),
            MetricsFile::Airtime => measured.airtime.clone_from(&all.airtime),
            MetricsFile::Routes => measured.routes.clone_from(&all.routes),
            MetricsFile::Interfaces => measured.interfaces.clone_from(&all.interfaces),
            MetricsFile::Stations => measured.stations.clone_from(&all.stations),
        }
    }
    measured
}

#[rstest]
#[case::delivered("metric = \"delivered\"\nflow = \"p\"", &[])]
#[case::delay_s("metric = \"delay_s\"\nflow = \"p\"", &[])]
#[case::pdv_s("metric = \"pdv_s\"\nflow = \"p\"", &[])]
#[case::gap_s("metric = \"gap_s\"\nflow = \"p\"", &[])]
#[case::reroute_s("metric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"", &[])]
#[case::throughput_mbps_of_datagrams("metric = \"throughput_mbps\"\nflow = \"p\"", &[])]
#[case::throughput_mbps_of_a_stream("metric = \"throughput_mbps\"\nflow = \"s\"", &[])]
#[case::completed("metric = \"completed\"\nflow = \"t\"", &[])]
#[case::handshake_s("metric = \"handshake_s\"\nflow = \"t\"", &[])]
#[case::ttfb_s("metric = \"ttfb_s\"\nflow = \"t\"", &[])]
#[case::ttlb_s("metric = \"ttlb_s\"\nflow = \"t\"", &[])]
#[case::control_pct("metric = \"control_pct\"", &[MetricsFile::Channel])]
#[case::flood_pct("metric = \"flood_pct\"", &[MetricsFile::Channel])]
#[case::busy_pct("metric = \"busy_pct\"", &[MetricsFile::Channel])]
#[case::formation_s("metric = \"formation_s\"", &[MetricsFile::Routes])]
#[case::route_switch_s("metric = \"route_switch_s\"\nevent = \"link_cut\"", &[MetricsFile::Routes])]
#[case::route_changes_per_min("metric = \"route_changes_per_min\"", &[MetricsFile::Routes])]
#[case::looped("metric = \"looped\"", &[MetricsFile::Routes])]
#[case::peers("metric = \"peers\"", &[MetricsFile::Interfaces, MetricsFile::Stations])]
#[case::on_channel("metric = \"on_channel\"", &[MetricsFile::Interfaces])]
#[case::channel_mhz("metric = \"channel_mhz\"\nband = \"mesh5\"", &[MetricsFile::Interfaces])]
#[case::channel_move_s("metric = \"channel_move_s\"", &[MetricsFile::Interfaces])]
#[case::frames(
    "metric = \"frames\"\ncategory = \"fragment\"",
    &[MetricsFile::Channel, MetricsFile::Airtime]
)]
#[case::airtime_pct(
    "metric = \"airtime_pct\"\ncategory = \"fragment\"",
    &[MetricsFile::Channel, MetricsFile::Airtime]
)]
fn a_metric_reads_the_files_its_samples_come_from(
    #[case] fields: &str,
    #[case] files: &[MetricsFile],
) {
    let run = run(fields);
    let assert: &Assert = run.asserts().first().expect("one assert");
    assert_eq!(assert.metric().reads(), files);
    let all = measured();
    let samples_of = |files: &[MetricsFile]| {
        let (of, measured) = (assert.window(), only(&all, files));
        match assert.metric() {
            MetricRef::Trend(metric) => numbers(metric, of, &run, &measured).map(Samples::Trend),
            MetricRef::Rate(metric) => marks(metric, of, &run, &measured).map(Samples::Rate),
        }
        .expect("samples")
    };
    // The files it reads are enough: the others change none of its samples.
    assert_eq!(samples_of(files), samples_of(MetricsFile::VARIANTS));
    // Each of them changes some.
    for file in files {
        let others: Vec<MetricsFile> = files.iter().copied().filter(|f| f != file).collect();
        assert_ne!(samples_of(&others), samples_of(files), "without {file:?}");
    }
}
