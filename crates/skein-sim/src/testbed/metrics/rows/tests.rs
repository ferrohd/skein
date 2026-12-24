// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the metrics' files.

use std::fs;

use super::*;
use crate::testbed::metrics::{Channel, Plink, Width};

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

fn mac(text: &str) -> MacAddress {
    text.parse().expect("a MAC")
}

#[tokio::test]
async fn each_file_has_its_header_and_rows_in_exact_decimals_with_each_macs_node() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let t = Duration::from_micros(12_345_678);
    for row in [
        MetricRow::Route {
            t,
            node: node(1),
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
            node: node(1),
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
            node: node(1),
            band: Band::Mesh24,
            station: Station {
                address: mac("02:73:00:04:00:24"),
                plink: Some(Plink::Established),
                signal_dbm: Some(-61),
                signal_avg_dbm: Some(-62),
                expected_kbps: Some(52_031),
                tx_bitrate: Some(1440),
                rx_bitrate: None,
                inactive: Some(Duration::from_millis(40)),
                tx_packets: Some(10),
                tx_retries: Some(1),
                tx_failed: Some(0),
                rx_packets: Some(12),
            },
        },
        MetricRow::Interface {
            t,
            node: node(1),
            interface: Interface::new(
                Band::Mesh5,
                5,
                Some(Channel {
                    frequency_mhz: 5660,
                    width: Some(Width::Mhz40),
                    center1_mhz: Some(5670),
                }),
            ),
        },
        MetricRow::Interface {
            t,
            node: node(1),
            interface: Interface::new(Band::Mesh24, 4, None),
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
}

#[tokio::test]
async fn a_width_the_kernel_left_out_is_an_empty_column() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let t = Duration::from_secs(3);
    for width in [None, Some(Width::NoHt20), Some(Width::Mhz80Plus80)] {
        let channel = Channel {
            frequency_mhz: 2412,
            width,
            center1_mhz: Some(2412),
        };
        let interface = Interface::new(Band::Mesh24, 4, Some(channel));
        rows.send(MetricRow::Interface {
            t,
            node: node(2),
            interface,
        })
        .await
        .expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    assert_eq!(
        fs::read_to_string(dir.path().join("interfaces.csv")).expect("a file"),
        "t_s,node,band,frequency_mhz,width,center1_mhz\n\
         3.000000,2,mesh24,2412,,2412\n\
         3.000000,2,mesh24,2412,20-noht,2412\n\
         3.000000,2,mesh24,2412,80+80,2412\n"
    );
}
