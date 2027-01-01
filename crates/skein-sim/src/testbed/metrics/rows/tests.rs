// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the metrics' files.

use std::fs;

use rstest::rstest;
use skein_common::radio::{PeerLink as Plink, Width};
use skein_common::testing::{if_index, mac, node_id};

use super::*;
use crate::output::columns::testing::header;
use skein_netlink::nl80211::{Channel, StationInfo};
use skein_netlink::testing::interface;

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "a row of each file written, then the stations' and interfaces' read back"
)]
async fn each_file_has_its_header_and_rows_in_exact_decimals_with_each_macs_node() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let t = Duration::from_micros(12_345_678);
    for row in [
        MetricRow::Route {
            t,
            node: node_id(1),
            route: Route {
                originator: mac("02:73:00:07:00:24"),
                next_hop: mac("02:73:00:04:00:05"),
                band: Band::Mesh5,
                throughput: Throughput::from_kbps(61_616),
                last_seen: Duration::from_millis(120),
            },
        },
        MetricRow::Neighbour {
            t,
            node: node_id(1),
            neighbour: Neighbour {
                // Not a node's: no node column.
                address: mac("0a:00:00:00:00:01"),
                band: Band::Mesh24,
                throughput: Throughput::from_kbps(500),
                last_seen: Duration::from_millis(4),
            },
        },
        MetricRow::Station {
            t,
            node: node_id(1),
            band: Band::Mesh24,
            station: Station {
                address: mac("02:73:00:04:00:24"),
                info: StationInfo {
                    plink: Some(Plink::Established),
                    signal: Some(Signal::from_dbm(-61)),
                    signal_avg: Some(Signal::from_dbm(-62)),
                    expected_throughput: Some(Throughput::from_kbps(52_031)),
                    tx_bitrate: Some(Bitrate::from_100kbps(1440)),
                    rx_bitrate: None,
                    inactive: Some(Duration::from_millis(40)),
                    tx_packets: Some(10),
                    tx_retries: Some(1),
                    tx_failed: Some(0),
                    rx_packets: Some(12),
                },
            },
        },
        MetricRow::Interface {
            t,
            node: node_id(1),
            interface: interface(
                Band::Mesh5,
                if_index(5),
                Some(Channel {
                    frequency: Khz::from_mhz(5660),
                    width: Some(Width::Mhz40),
                    center1: Some(Khz::from_mhz(5670)),
                }),
            ),
        },
        MetricRow::Interface {
            t,
            node: node_id(1),
            interface: interface(Band::Mesh24, if_index(4), None),
        },
    ] {
        rows.send(row).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    let read = |name: &str| fs::read_to_string(dir.path().join(name)).expect("a file");
    assert_eq!(
        read("originators.csv"),
        "t_s,node,originator,originator_node,next_hop,next_hop_node,band,throughput_mbps,\
         last_seen_ms\n12.345678,1,02:73:00:07:00:24,7,02:73:00:04:00:05,4,mesh5,61.616,120\n"
    );
    assert_eq!(
        read("neighbours.csv"),
        "t_s,node,neighbour,neighbour_node,band,throughput_mbps,last_seen_ms\n\
         12.345678,1,0a:00:00:00:00:01,,mesh24,0.500,4\n"
    );
    assert_eq!(
        read("stations.csv"),
        "t_s,node,band,station,station_node,plink,signal_dbm,signal_avg_dbm,expected_mbps,\
         tx_bitrate_mbps,rx_bitrate_mbps,inactive_ms,tx_packets,tx_retries,tx_failed,rx_packets\n\
         12.345678,1,mesh24,02:73:00:04:00:24,4,ESTAB,-61,-62,52.031,144.0,,40,10,1,0,12\n"
    );
    assert_eq!(
        read("interfaces.csv"),
        "t_s,node,band,frequency_mhz,width,center1_mhz\n\
         12.345678,1,mesh5,5660,40,5670\n\
         12.345678,1,mesh24,,,\n"
    );
    // Read back as written, for the asserts.
    assert_eq!(
        read_stations(dir.path()).expect("read back"),
        [StationSample {
            t,
            node: node_id(1),
            band: Band::Mesh24,
            plink: Some(Plink::Established),
        }]
    );
    assert_eq!(
        read_interfaces(dir.path()).expect("read back"),
        [
            InterfaceSample {
                t,
                node: node_id(1),
                band: Band::Mesh5,
                frequency: Some(Khz::from_mhz(5660)),
            },
            InterfaceSample {
                t,
                node: node_id(1),
                band: Band::Mesh24,
                frequency: None,
            },
        ]
    );
}

/// `row` in `stations.csv`: the file, its header and the row.
fn in_stations(row: &str) -> (&'static str, String, String) {
    let header = header::<StationRecord<String>>();
    (STATIONS_FILE, header, row.to_owned())
}

/// `row` in `interfaces.csv`: the file, its header and the row.
fn in_interfaces(row: &str) -> (&'static str, String, String) {
    let header = header::<InterfaceRecord<String>>();
    (INTERFACES_FILE, header, row.to_owned())
}

#[rstest]
#[case::an_unknown_peer_link_state(
    in_stations("1.000000,1,mesh24,02:73:00:04:00:24,4,OPEN,-61,-62,,,,,,,,"),
    "measurements-row"
)]
#[case::a_station_of_node_0(
    in_stations("1.000000,0,mesh24,02:73:00:04:00:24,4,ESTAB,-61,-62,,,,,,,,"),
    "measurements-row"
)]
#[case::an_expected_throughput_to_the_100_kbit_s(
    in_stations("1.000000,1,mesh24,02:73:00:04:00:24,4,ESTAB,-61,-62,52.0,,,,,,,"),
    "measurements-unreadable"
)]
#[case::a_bitrate_to_the_10_kbit_s(
    in_stations("1.000000,1,mesh24,02:73:00:04:00:24,4,ESTAB,-61,-62,,144.00,,,,,,"),
    "measurements-unreadable"
)]
#[case::an_unknown_width(in_interfaces("1.000000,1,mesh5,5660,30,5670"), "measurements-row")]
#[case::an_unknown_band(in_interfaces("1.000000,1,mesh6,5660,40,5670"), "measurements-row")]
#[case::a_frequency_that_is_no_number(
    in_interfaces("1.000000,1,mesh5,high,40,5670"),
    "measurements-unreadable"
)]
#[case::a_frequency_off_a_whole_mhz(
    in_interfaces("1.000000,1,mesh5,5660.5,40,5670"),
    "measurements-unreadable"
)]
#[case::a_frequency_beyond_a_u32_of_khz(
    in_interfaces("1.000000,1,mesh5,4294968,40,5670"),
    "measurements-unreadable"
)]
#[case::a_centre_beyond_a_u32_of_khz(
    in_interfaces("1.000000,1,mesh5,5660,40,4294968"),
    "measurements-unreadable"
)]
#[case::a_signal_below_an_i8_of_dbm(
    in_stations("1.000000,1,mesh24,02:73:00:04:00:24,4,ESTAB,-129,-62,,,,,,,,"),
    "measurements-unreadable"
)]
fn a_stations_or_interfaces_file_that_is_not_what_the_metrics_write_is_refused(
    #[case] written: (&str, String, String),
    #[case] refusal: &str,
) {
    let (file, header, row) = written;
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join(file), format!("{header}\n{row}\n")).expect("written");
    let refused = if file == STATIONS_FILE {
        read_stations(dir.path()).map(|_| ())
    } else {
        read_interfaces(dir.path()).map(|_| ())
    };
    assert_eq!(
        refused.as_ref().map_err(ReadError::kind).err(),
        Some(refusal),
        "{refused:?}"
    );
}

#[tokio::test]
async fn each_measure_at_its_types_limits_is_written_exactly_and_read_back() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let t = Duration::from_secs(1);
    let station = MetricRow::Station {
        t,
        node: node_id(1),
        band: Band::Mesh24,
        station: Station {
            address: mac("02:73:00:04:00:24"),
            info: StationInfo {
                plink: None,
                signal: Some(Signal::from_dbm(i8::MIN)),
                signal_avg: Some(Signal::from_dbm(i8::MAX)),
                expected_throughput: Some(Throughput::from_kbps(u32::MAX)),
                tx_bitrate: Some(Bitrate::from_100kbps(u32::MAX)),
                rx_bitrate: Some(Bitrate::from_100kbps(0)),
                inactive: None,
                tx_packets: None,
                tx_retries: None,
                tx_failed: None,
                rx_packets: None,
            },
        },
    };
    // The highest frequency a u32 of kHz holds: 4_294_967.295 MHz.
    let highest = Khz::from_mhz(4_294_967);
    let interface = MetricRow::Interface {
        t,
        node: node_id(1),
        interface: interface(
            Band::Mesh5,
            if_index(5),
            Some(Channel {
                frequency: highest,
                width: None,
                center1: Some(highest),
            }),
        ),
    };
    for row in [station, interface] {
        rows.send(row).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    let read = |name: &str| fs::read_to_string(dir.path().join(name)).expect("a file");
    assert_eq!(
        read("stations.csv"),
        format!(
            "{}\n1.000000,1,mesh24,02:73:00:04:00:24,4,,-128,127,4294967.295,429496729.5,0.0,,,,,\n",
            header::<StationRecord<String>>()
        )
    );
    assert_eq!(
        read("interfaces.csv"),
        format!(
            "{}\n1.000000,1,mesh5,4294967,,4294967\n",
            header::<InterfaceRecord<String>>()
        )
    );
    assert_eq!(
        read_stations(dir.path()).expect("read back"),
        [StationSample {
            t,
            node: node_id(1),
            band: Band::Mesh24,
            plink: None,
        }]
    );
    assert_eq!(
        read_interfaces(dir.path()).expect("read back"),
        [InterfaceSample {
            t,
            node: node_id(1),
            band: Band::Mesh5,
            frequency: Some(highest),
        }]
    );
}

#[tokio::test]
async fn each_route_reads_back_as_written_and_one_through_an_address_of_no_node_is_left_out() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let route = |t: u64, originator, next_hop, band| MetricRow::Route {
        t: Duration::from_micros(t),
        node: node_id(4),
        route: Route {
            originator: mac(originator),
            next_hop: mac(next_hop),
            band,
            throughput: Throughput::from_kbps(1000),
            last_seen: Duration::from_millis(10),
        },
    };
    for row in [
        route(
            1_000_001,
            "02:73:00:07:00:24",
            "02:73:00:07:00:24",
            Band::Mesh24,
        ),
        route(
            2_000_002,
            "02:73:00:07:00:24",
            "02:73:00:01:00:05",
            Band::Mesh5,
        ),
        // Neither is a node's.
        route(
            2_000_002,
            "0a:00:00:00:00:01",
            "02:73:00:01:00:05",
            Band::Mesh5,
        ),
        route(
            2_000_002,
            "02:73:00:07:00:24",
            "0a:00:00:00:00:01",
            Band::Mesh5,
        ),
    ] {
        rows.send(row).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    let sample = |t: u64, next_hop: u8, band| RouteSample {
        t: Duration::from_micros(t),
        node: node_id(4),
        originator: node_id(7),
        next_hop: node_id(next_hop),
        band,
    };
    assert_eq!(
        read_routes(dir.path()).expect("read back"),
        [
            sample(1_000_001, 7, Band::Mesh24),
            sample(2_000_002, 1, Band::Mesh5)
        ]
    );
}

#[rstest]
#[case::an_unknown_band(
    "1.000000,4,02:73:00:07:00:24,7,02:73:00:07:00:24,7,mesh6,1.000,10",
    "measurements-row"
)]
#[case::node_0(
    "1.000000,0,02:73:00:07:00:24,7,02:73:00:07:00:24,7,mesh24,1.000,10",
    "measurements-row"
)]
#[case::an_originator_of_no_node_id(
    "1.000000,4,02:73:00:07:00:24,255,02:73:00:07:00:24,7,mesh24,1.000,10",
    "measurements-row"
)]
#[case::a_time_to_the_millisecond(
    "1.000,4,02:73:00:07:00:24,7,02:73:00:07:00:24,7,mesh24,1.000,10",
    "measurements-unreadable"
)]
#[case::a_throughput_to_the_100_kbit_s(
    "1.000000,4,02:73:00:07:00:24,7,02:73:00:07:00:24,7,mesh24,1.0,10",
    "measurements-unreadable"
)]
fn an_originators_file_that_is_not_what_the_metrics_write_is_refused(
    #[case] row: &str,
    #[case] refusal: &str,
) {
    let header = header::<OriginatorRecord<String>>();
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(
        dir.path().join(ORIGINATORS_FILE),
        format!("{header}\n{row}\n"),
    )
    .expect("written");
    let refused = read_routes(dir.path());
    assert_eq!(
        refused.as_ref().map_err(ReadError::kind).err(),
        Some(refusal),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_width_the_kernel_left_out_is_an_empty_column() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let t = Duration::from_secs(3);
    for width in [None, Some(Width::NoHt20), Some(Width::Mhz80Plus80)] {
        let channel = Channel {
            frequency: Khz::from_mhz(2412),
            width,
            center1: Some(Khz::from_mhz(2412)),
        };
        let interface = interface(Band::Mesh24, if_index(4), Some(channel));
        rows.send(MetricRow::Interface {
            t,
            node: node_id(2),
            interface,
        })
        .await
        .expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    assert_eq!(
        fs::read_to_string(dir.path().join("interfaces.csv")).expect("a file"),
        format!(
            "{}\n\
             3.000000,2,mesh24,2412,,2412\n\
             3.000000,2,mesh24,2412,20-noht,2412\n\
             3.000000,2,mesh24,2412,80+80,2412\n",
            header::<InterfaceRecord<String>>()
        )
    );
}

#[rstest]
#[case::none(0, "0.000")]
#[case::one_kbps(1, "0.001")]
#[case::half_a_mbps(500, "0.500")]
#[case::a_throughput(61_616, "61.616")]
#[case::the_largest(u32::MAX, "4294967.295")]
fn a_throughput_is_written_in_mbps_to_the_kbps_and_reads_back_as_written(
    #[case] kbps: u32,
    #[case] text: &str,
) {
    let written = throughput_mbps(Throughput::from_kbps(kbps));
    assert_eq!(written.to_string(), text);
    assert_eq!(text.parse(), Ok(written), "read back");
}

#[rstest]
#[case::none(0, "0.0")]
#[case::a_hundred_kbps(1, "0.1")]
#[case::a_bitrate(1440, "144.0")]
#[case::the_largest(u32::MAX, "429496729.5")]
fn a_bitrate_is_written_in_mbps_to_the_100_kbps_and_reads_back_as_written(
    #[case] units: u32,
    #[case] text: &str,
) {
    let written = bitrate_mbps(Bitrate::from_100kbps(units));
    assert_eq!(written.to_string(), text);
    assert_eq!(text.parse(), Ok(written), "read back");
}
