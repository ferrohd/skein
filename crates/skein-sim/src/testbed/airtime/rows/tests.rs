// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the airtime's files.

use std::collections::BTreeMap;
use std::fs;

use rstest::rstest;
use skein_common::testing::node_id;
use skein_sim_model::testing::percent;

use super::*;
use crate::output::columns::testing::header;
use crate::testbed::airtime::units::Octets;

#[tokio::test]
async fn each_second_is_its_airtime_rows_and_a_row_per_band_with_its_shares() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path()).expect("started");
    let second = Second {
        airtime: BTreeMap::from([
            (
                (Band::Mesh5, Some(node_id(1)), Category::Beacon),
                Totals {
                    frames: 5,
                    tries: 5,
                    bytes: Octets::new(1000),
                    time: Duration::from_micros(1480),
                },
            ),
            (
                (Band::Mesh5, None, Category::Flood),
                Totals {
                    frames: 2,
                    tries: 3,
                    bytes: Octets::new(3000),
                    time: Duration::from_micros(696),
                },
            ),
        ]),
        channels: BTreeMap::from([
            (Band::Mesh24, Channel::default()),
            (
                Band::Mesh5,
                Channel {
                    frames: 7,
                    busy: Duration::from_micros(2176),
                    control: Duration::from_micros(1480),
                    flood: Duration::from_micros(696),
                    missed: 1,
                },
            ),
        ]),
    };
    write_seconds(&rows, &[(RunSecond::of(Duration::from_secs(12)), second)])
        .await
        .expect("written");
    write_seconds(&rows, &[]).await.expect("nothing to write");
    drop(rows);
    writer.join().expect("joined");
    let read = |name: &str| fs::read_to_string(dir.path().join(name)).expect("a file");
    assert_eq!(
        read("airtime.csv"),
        "t_s,band,node,category,frames,tries,bytes,airtime_us\n\
         12.000000,mesh5,,flood,2,3,3000,696\n\
         12.000000,mesh5,1,beacon,5,5,1000,1480\n"
    );
    assert_eq!(
        read("channel.csv"),
        "t_s,band,frames,busy_us,busy_pct,control_us,control_pct,flood_us,flood_pct,missed\n\
         12.000000,mesh24,0,0,0.0000,0,0.0000,0,0.0000,0\n\
         12.000000,mesh5,7,2176,0.2176,1480,0.1480,696,0.0696,1\n"
    );
    let second = |band, busy_pct, control_pct, flood_pct| ChannelSecond {
        t: Duration::from_secs(12),
        band,
        busy_pct: percent(busy_pct),
        control_pct: percent(control_pct),
        flood_pct: percent(flood_pct),
    };
    assert_eq!(
        read_airtime(dir.path()).expect("read back"),
        [
            AirtimeSample {
                t: Duration::from_secs(12),
                band: Band::Mesh5,
                node: None,
                category: Category::Flood,
                frames: 2,
                airtime: Duration::from_micros(696),
            },
            AirtimeSample {
                t: Duration::from_secs(12),
                band: Band::Mesh5,
                node: Some(node_id(1)),
                category: Category::Beacon,
                frames: 5,
                airtime: Duration::from_micros(1480),
            },
        ]
    );
    assert_eq!(
        read_channel(dir.path()).expect("read back"),
        [
            second(Band::Mesh24, 0.0, 0.0, 0.0),
            second(Band::Mesh5, 0.2176, 0.148, 0.0696)
        ]
    );
}

#[rstest]
#[case::an_unknown_category("1.000000,mesh5,1,fragments,1,1,100,10", "measurements-row")]
#[case::node_0("1.000000,mesh5,0,fragment,1,1,100,10", "measurements-row")]
#[case::an_unknown_band("1.000000,mesh6,1,fragment,1,1,100,10", "measurements-row")]
#[case::an_airtime_in_seconds("1.000000,mesh5,1,fragment,1,1,100,0.5", "measurements-unreadable")]
fn an_airtime_file_that_is_not_what_the_airtime_writes_is_refused(
    #[case] row: &str,
    #[case] refusal: &str,
) {
    let header = header::<AirtimeRecord<String>>();
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join(AIRTIME_FILE), format!("{header}\n{row}\n")).expect("written");
    let refused = read_airtime(dir.path());
    assert_eq!(
        refused.as_ref().map_err(ReadError::kind).err(),
        Some(refusal),
        "{refused:?}"
    );
}

#[rstest]
#[case::a_share_of_two_decimals(
    "1.000000,mesh5,0,0,0.00,0,0.0000,0,0.0000,0",
    "measurements-unreadable"
)]
#[case::a_share_as_an_exponent(
    "1.000000,mesh5,0,0,1e1,0,0.0000,0,0.0000,0",
    "measurements-unreadable"
)]
#[case::an_infinite_share(
    "1.000000,mesh5,0,0,inf,0,0.0000,0,0.0000,0",
    "measurements-unreadable"
)]
#[case::an_unknown_band("1.000000,mesh6,0,0,0.0000,0,0.0000,0,0.0000,0", "measurements-row")]
fn a_channel_file_that_is_not_what_the_airtime_writes_is_refused(
    #[case] row: &str,
    #[case] refusal: &str,
) {
    let header = header::<ChannelRecord<String>>();
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join(CHANNEL_FILE), format!("{header}\n{row}\n")).expect("written");
    let refused = read_channel(dir.path());
    assert_eq!(
        refused.as_ref().map_err(ReadError::kind).err(),
        Some(refusal),
        "{refused:?}"
    );
}

#[rstest]
#[case::none(0, "0.0000")]
#[case::one_microsecond(1, "0.0001")]
#[case::a_microsecond_short_of_the_second(999_999, "99.9999")]
#[case::the_whole_second(1_000_000, "100.0000")]
#[case::more_than_the_second(1_234_567, "123.4567")]
fn a_busy_share_is_exact_to_the_microsecond(#[case] micros: u64, #[case] text: &str) {
    let mut csv = ::csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(Vec::new());
    csv.serialize([Fixed::<4>::from(micros)]).expect("written");
    let written = String::from_utf8(csv.into_inner().expect("flushed")).expect("text");
    assert_eq!(written.trim_end(), text);
}
