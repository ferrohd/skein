// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `events.csv`.

use std::collections::BTreeSet;
use std::fs;
use std::io;

use rstest::rstest;
use skein_common::testing::{ms, node_id, secs};
use skein_sim_model::ids::Link;
use skein_sim_model::scenario::{Acted, Run};
use skein_sim_model::testing::{played, static_node};

use super::testing::read_rows;
use super::*;
use crate::output::columns::testing::header;
use crate::testbed::fakes::run;

/// The actions of `events`, in a run of nodes 1 and 4.
fn actions(events: &str) -> Vec<Action> {
    let run: Run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        events.to_owned(),
    ]
    .concat());
    run.events().iter().map(|event| event.action).collect()
}

#[test]
fn each_row_is_written_out_at_once_with_what_its_event_acts_on() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    let mut log = EventLog::start(&path).expect("started");
    let read = || fs::read_to_string(&path).expect("the file");
    assert_eq!(read(), format!("{}\n", header::<EventRecord<String>>()));
    let [reboot, cut, jam] = actions(
        "[[events]]\nat_s = 5\nkind = \"reboot\"\nnode = 4\n\
         [[events]]\nat_s = 6\nkind = \"link_cut\"\nnodes = [4, 1]\nband = \"mesh5\"\n\
         [[events]]\nat_s = 7\nkind = \"jam_band\"\nnode = 1\nband = \"mesh24\"\n\
         interference_dbm = -80\nduration_s = 2\n",
    )[..] else {
        panic!("three events");
    };
    let power = Detail::Power {
        took: ms(7_012),
        off: Some(Duration::from_micros(8_000_123)),
        on: Some(ms(12_005)),
    };
    log.record(EventRow::of(reboot, ms(5_000), ms(3), power))
        .expect("recorded");
    // In the file once `record` returns, while the log is open.
    assert_eq!(
        read().lines().last(),
        Some("5.000000,reboot,4,,,3,7012,8.000123,12.005000,,")
    );
    let cut = EventRow::of(cut, ms(6_000), Duration::ZERO, Detail::Medium { links: 4 });
    log.record(cut).expect("recorded");
    log.record(EventRow::jam_end(
        ms(9_000),
        node_id(1),
        Band::Mesh24,
        ms(1),
        2,
    ))
    .expect("recorded");
    log.record(EventRow::of(jam, ms(7_000), Duration::ZERO, Detail::Plain))
        .expect("recorded");
    log.close().expect("closed");
    assert_eq!(
        read(),
        "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n\
         5.000000,reboot,4,,,3,7012,8.000123,12.005000,,\n\
         6.000000,link_cut,1,4,mesh5,0,,,,4,\n\
         9.000000,jam_band,1,,mesh24,1,,,,2,end\n\
         7.000000,jam_band,1,,mesh24,0,,,,,\n"
    );
    // Read back as played: each started late by its `late_ms`, with what it acted on; a jammer's
    // end is no event.
    let link = Link::new(node_id(4), node_id(1)).expect("two nodes");
    assert_eq!(
        super::read(&path).expect("read back"),
        [
            played(ms(5_003), EventKind::Reboot, Acted::Node(node_id(4)), None),
            played(
                ms(6_000),
                EventKind::LinkCut,
                Acted::Link(link),
                Some(Band::Mesh5)
            ),
            played(
                ms(7_000),
                EventKind::JamBand,
                Acted::Node(node_id(1)),
                Some(Band::Mesh24)
            ),
        ]
    );
}

#[rstest]
#[case::an_unknown_kind("5.000000,explode,4,,,3,,,,,", "measurements-row")]
#[case::an_unknown_note("5.000000,reboot,4,,,3,,,,,later", "measurements-row")]
#[case::node_0("5.000000,reboot,0,,,3,,,,,", "measurements-row")]
#[case::an_unknown_band("5.000000,radar,4,,mesh6,3,,,,,", "measurements-row")]
#[case::a_lateness_in_seconds("5.000000,reboot,4,,,0.003,,,,,", "measurements-unreadable")]
#[case::no_node("5.000000,reboot,,,,3,,,,,", "measurements-row")]
#[case::a_link_event_without_its_peer("5.000000,link_cut,4,,,3,,,,4,", "measurements-row")]
#[case::a_link_from_a_node_to_itself("5.000000,link_cut,4,4,,3,,,,4,", "measurements-row")]
#[case::a_nodes_event_with_a_peer("5.000000,crash,4,1,,3,,,,,", "measurements-row")]
fn an_events_file_that_is_not_what_the_log_writes_is_refused(
    #[case] row: &str,
    #[case] refusal: &str,
) {
    let header = header::<EventRecord<String>>();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    fs::write(&path, format!("{header}\n{row}\n")).expect("written");
    let refused = super::read(&path);
    assert_eq!(
        refused.as_ref().map_err(ReadError::kind).err(),
        Some(refusal),
        "{refused:?}"
    );
}

#[test]
fn a_run_killed_after_its_first_event_leaves_its_row_in_the_file() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    let mut log = EventLog::start(&path).expect("started");
    let [radar] = actions("[[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n")[..] else {
        panic!("one event");
    };
    log.record(EventRow::of(radar, secs(3.0), ms(2), Detail::Plain))
        .expect("recorded");
    // Killed: nothing of the log's runs after `record`, not even its writer's drop, which would
    // write out what it held. What the kernel took from a write survives the process.
    std::mem::forget(log);
    assert_eq!(
        fs::read_to_string(&path).expect("the file"),
        format!(
            "{}\n3.000000,radar,4,,mesh5,2,,,,,\n",
            header::<EventRecord<String>>()
        )
    );
}

#[test]
fn a_row_that_cannot_be_written_is_reported_once_and_the_log_writes_no_more() {
    // A disk with no room left.
    let mut log = EventLog::on_device(Path::new("/dev/full"));
    let [radar] = actions("[[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n")[..] else {
        panic!("one event");
    };
    let row = EventRow::of(radar, secs(3.0), Duration::ZERO, Detail::Plain);
    let failed = log.record(row).expect_err("no room");
    assert!(
        matches!(
            &failed,
            EventLogError::Rows(CsvError::Io { source, .. })
                if source.kind() == io::ErrorKind::StorageFull
        ),
        "{failed:?}"
    );
    let after = log.record(row).expect_err("stopped");
    assert!(matches!(after, EventLogError::Stopped), "{after:?}");
    assert_eq!(after.kind(), "event-log-stopped");
    // The run reports the row's error; closing the log does not report it again.
    log.close().expect("nothing more to report");
}

#[test]
fn each_detail_fills_its_columns_and_leaves_the_others_empty() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    let mut log = EventLog::start(&path).expect("started");
    // Node 4 a gateway, for its uplink's event.
    let [crash, up, uplink] = actions(
        "[nodes.settings]\ngateway.uplink_enabled = true\n\
         [[events]]\nat_s = 1\nkind = \"crash\"\nnode = 1\n\
         [[events]]\nat_s = 2\nkind = \"node_up\"\nnode = 1\n\
         [[events]]\nat_s = 3\nkind = \"uplink_down\"\nnode = 4\n",
    )[..] else {
        panic!("three events");
    };
    for row in [
        EventRow::of(
            crash,
            secs(1.0),
            Duration::ZERO,
            Detail::Power {
                took: secs(3.0),
                off: Some(secs(1.0)),
                on: None,
            },
        ),
        EventRow::of(
            up,
            secs(2.0),
            Duration::ZERO,
            Detail::Power {
                took: secs(5.0),
                off: None,
                on: Some(secs(7.0)),
            },
        ),
        EventRow::of(uplink, secs(3.0), Duration::ZERO, Detail::Placeholder),
    ] {
        log.record(row).expect("recorded");
    }
    log.close().expect("closed");
    assert_eq!(
        fs::read_to_string(&path).expect("the file"),
        format!(
            "{}\n\
             1.000000,crash,1,,,0,3000,1.000000,,,\n\
             2.000000,node_up,1,,,0,5000,,7.000000,,\n\
             3.000000,uplink_down,4,,,0,,,,,placeholder\n",
            header::<EventRecord<String>>()
        )
    );
}

#[test]
fn the_tests_reader_rebuilds_every_kind_of_row_from_its_columns() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    let mut log = EventLog::start(&path).expect("started");
    // Node 4 with an EUD and a gateway, for their events.
    let [eud, degrade, cut, jam, uplink, radar, reboot, crash, up] = actions(
        "eud = { attached = true }\n[nodes.settings]\ngateway.uplink_enabled = true\n\
         [[events]]\nat_s = 1\nkind = \"eud_detach\"\nnode = 4\n\
         [[events]]\nat_s = 2\nkind = \"link_degrade\"\nnodes = [1, 4]\nband = \"mesh24\"\n\
         attenuation_db = 6\n\
         [[events]]\nat_s = 2.5\nkind = \"link_cut\"\nnodes = [4, 1]\n\
         [[events]]\nat_s = 3\nkind = \"jam_band\"\nnode = 1\nband = \"mesh24\"\n\
         interference_dbm = -80\nduration_s = 2\n\
         [[events]]\nat_s = 6\nkind = \"uplink_down\"\nnode = 4\n\
         [[events]]\nat_s = 7\nkind = \"radar\"\nnode = 4\n\
         [[events]]\nat_s = 8\nkind = \"reboot\"\nnode = 1\n\
         [[events]]\nat_s = 20\nkind = \"crash\"\nnode = 4\n\
         [[events]]\nat_s = 30\nkind = \"node_up\"\nnode = 4\n",
    )[..] else {
        panic!("nine events");
    };
    let power = |took, off: Option<u64>, on: Option<u64>| Detail::Power {
        took: ms(took),
        off: off.map(Duration::from_micros),
        on: on.map(Duration::from_micros),
    };
    let rows = [
        EventRow::of(eud, ms(1_000), Duration::ZERO, Detail::Plain),
        EventRow::of(degrade, ms(2_000), ms(1), Detail::Medium { links: 2 }),
        EventRow::of(cut, ms(2_500), Duration::ZERO, Detail::Medium { links: 4 }),
        EventRow::of(jam, ms(3_000), Duration::ZERO, Detail::Medium { links: 0 }),
        EventRow::jam_end(ms(5_000), node_id(1), Band::Mesh24, ms(2), 1),
        EventRow::of(uplink, ms(6_000), Duration::ZERO, Detail::Placeholder),
        EventRow::of(radar, ms(7_000), ms(6_000), Detail::Plain),
        EventRow::of(
            reboot,
            ms(8_000),
            Duration::ZERO,
            power(7_012, Some(11_000_123), Some(15_012_000)),
        ),
        EventRow::of(
            crash,
            ms(20_000),
            ms(3),
            power(2_500, Some(20_003_001), None),
        ),
        EventRow::of(
            up,
            ms(30_000),
            Duration::ZERO,
            power(4_000, None, Some(34_000_456)),
        ),
    ];
    for row in rows {
        log.record(row).expect("recorded");
    }
    assert_eq!(read_rows(&path), rows);
    // The production reader reads each event back as what it did, to what, when it started (its
    // time and how late); a jammer's end is not an event of its own.
    let events = [
        (eud, 1_000),
        (degrade, 2_001),
        (cut, 2_500),
        (jam, 3_000),
        (uplink, 6_000),
        (radar, 13_000),
        (reboot, 8_000),
        (crash, 20_003),
        (up, 30_000),
    ]
    .map(|(action, at)| PlayedEvent {
        at: ms(at),
        played: Played::from(action),
    });
    assert_eq!(super::read(&path).expect("read"), events);
    // A new kind of row fails to compile here, until it is in the table.
    let kinds: BTreeSet<&str> = rows
        .iter()
        .map(|row| match row.detail {
            Detail::Plain => "plain",
            Detail::Medium { .. } => "medium",
            Detail::JamEnd { .. } => "jam end",
            Detail::Placeholder => "placeholder",
            Detail::Power { .. } => "power",
        })
        .collect();
    assert_eq!(
        kinds,
        BTreeSet::from(["plain", "medium", "jam end", "placeholder", "power"])
    );
}

#[test]
fn a_log_is_never_written_over() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    fs::write(&path, "an earlier run's").expect("written");
    let refused = EventLog::start(&path).expect_err("refused");
    assert_eq!(refused.kind(), "rows-failed");
    assert_eq!(
        fs::read_to_string(&path).expect("the file"),
        "an earlier run's"
    );
}

#[test]
fn every_note_is_written_and_read_by_its_name() {
    skein_common::testing::assert_text_forms::<Note>(&["end", "placeholder"]);
}
