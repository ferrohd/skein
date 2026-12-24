// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `events.csv`.

use std::fs;

use skein_sim_model::scenario::Run;

use super::*;
use crate::testbed::fakes::{run, still};

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

/// The actions of `events`, in a run of nodes 1 and 4.
fn actions(events: &str) -> Vec<Action> {
    let run: Run = run(&[still(1, 0.0), still(4, 100.0), events.to_owned()].concat());
    run.events().iter().map(|event| event.action).collect()
}

#[tokio::test]
async fn each_row_is_written_out_at_once_with_what_its_event_acts_on() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("events.csv");
    let mut log = EventLog::start(&path).expect("started");
    let read = || fs::read_to_string(&path).expect("the file");
    assert_eq!(
        read(),
        "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n"
    );
    let [reboot, cut, jam] = actions(
        "[[events]]\nat_s = 5\nkind = \"reboot\"\nnode = 4\n\
         [[events]]\nat_s = 6\nkind = \"link_cut\"\nnodes = [4, 1]\nband = \"mesh5\"\n\
         [[events]]\nat_s = 7\nkind = \"jam_band\"\nnode = 1\nband = \"mesh24\"\n\
         interference_dbm = -80\nduration_s = 2\n",
    )[..] else {
        panic!("three events");
    };
    let ms = Duration::from_millis;
    log.record(EventRow {
        took: Some(ms(7_012)),
        off: Some(Duration::from_micros(8_000_123)),
        on: Some(ms(12_005)),
        ..EventRow::of(reboot, ms(5_000), ms(3))
    })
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
    log.record(EventRow {
        links: Some(4),
        ..EventRow::of(cut, ms(6_000), Duration::ZERO)
    })
    .await
    .expect("recorded");
    log.record(EventRow {
        links: Some(2),
        note: Some(Note::End),
        ..EventRow::jam_end(ms(9_000), node(1), Band::Mesh24, ms(1))
    })
    .await
    .expect("recorded");
    log.record(EventRow::of(jam, ms(7_000), Duration::ZERO))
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
