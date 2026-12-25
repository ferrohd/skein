// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `events.csv`.

use std::fs;

use skein_common::testing::{ms, node_id, secs};
use skein_sim_model::scenario::Run;
use skein_sim_model::testing::static_node;

use super::*;
use crate::testbed::csv::header;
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

#[tokio::test]
async fn each_row_is_written_out_at_once_with_what_its_event_acts_on() {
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
        .await
        .expect("recorded");
    // Written out while the log is open: the writer flushes each row it is asked to.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while read().lines().count() < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "the row is written out"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        read().lines().last(),
        Some("5.000000,reboot,4,,,3,7012,8.000123,12.005000,,")
    );
    let cut = EventRow::of(cut, ms(6_000), Duration::ZERO, Detail::Medium { links: 4 });
    log.record(cut).await.expect("recorded");
    log.record(EventRow::jam_end(
        ms(9_000),
        node_id(1),
        Band::Mesh24,
        ms(1),
        2,
    ))
    .await
    .expect("recorded");
    log.record(EventRow::of(jam, ms(7_000), Duration::ZERO, Detail::Plain))
        .await
        .expect("recorded");
    log.close().await.expect("closed");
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
            PlayedEvent {
                at: ms(5_003),
                kind: EventKind::Reboot,
                on: Acted::Node(node_id(4)),
                band: None,
            },
            PlayedEvent {
                at: ms(6_000),
                kind: EventKind::LinkCut,
                on: Acted::Link(link),
                band: Some(Band::Mesh5),
            },
            PlayedEvent {
                at: ms(7_000),
                kind: EventKind::JamBand,
                on: Acted::Node(node_id(1)),
                band: Some(Band::Mesh24),
            },
        ]
    );
}

#[test]
fn an_events_file_that_is_not_what_the_log_writes_is_refused() {
    let header = header::<EventRecord<String>>();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    for (case, row, refusal) in [
        (
            "an unknown kind",
            "5.000000,explode,4,,,3,,,,,",
            "measurements-row",
        ),
        (
            "an unknown note",
            "5.000000,reboot,4,,,3,,,,,later",
            "measurements-row",
        ),
        ("node 0", "5.000000,reboot,0,,,3,,,,,", "measurements-row"),
        (
            "an unknown band",
            "5.000000,radar,4,,mesh6,3,,,,,",
            "measurements-row",
        ),
        (
            "a lateness in seconds",
            "5.000000,reboot,4,,,0.003,,,,,",
            "measurements-unreadable",
        ),
        ("no node", "5.000000,reboot,,,,3,,,,,", "measurements-row"),
        (
            "a link event without its peer",
            "5.000000,link_cut,4,,,3,,,,4,",
            "measurements-row",
        ),
        (
            "a link from a node to itself",
            "5.000000,link_cut,4,4,,3,,,,4,",
            "measurements-row",
        ),
        (
            "a node's event with a peer",
            "5.000000,crash,4,1,,3,,,,,",
            "measurements-row",
        ),
    ] {
        fs::write(&path, format!("{header}\n{row}\n")).expect("written");
        let refused = super::read(&path);
        assert_eq!(
            refused.as_ref().map_err(ReadError::kind).err(),
            Some(refusal),
            "{case}: {refused:?}"
        );
    }
}

#[tokio::test]
async fn each_detail_fills_its_columns_and_leaves_the_others_empty() {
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
        log.record(row).await.expect("recorded");
    }
    log.close().await.expect("closed");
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
    skein_common::name::assert_text_forms::<Note>(&["end", "placeholder"]);
}
