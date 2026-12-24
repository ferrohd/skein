// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a run's report.

use std::time::Duration;

use skein_common::identity::NodeId;
use skein_sim_model::records::{Datagram, DatagramEvent, Destination, FlowRecords, Measurements};
use skein_sim_model::scenario::{FlowName, Run, Scenario};
use skein_sim_model::verdict;

use super::*;

/// A run of two nodes with a probe from 1 to 4 and three asserts on it: one that holds, one that
/// does not, and one without samples.
fn run(dir: &Path) -> Run {
    let file = dir.join("s.toml");
    fs::write(
        &file,
        "name = \"s\"\nduration_s = 60\nseed = 1\n\
         [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
         eud = { attached = true }\n\
         [[nodes]]\nid = 4\ntrajectory = { kind = \"static\", pos = [100.0, 0.0], height_m = 1.5 }\n\
         eud = { attached = true }\n\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 4\n\
         [[assert]]\nname = \"arrives\"\nmetric = \"delivered\"\nflow = \"p\"\n\
         thresholds = [\"rate >= 0.5\", \"count == 2\"]\n\
         [[assert]]\nmetric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"p(95) < 0.01\"]\n\
         [[assert]]\nmetric = \"gap_s\"\nflow = \"p\"\nreceiver = 1\nthresholds = [\"max < 1\"]\n",
    )
    .expect("written");
    Scenario::load(&file).expect("valid").default_run()
}

/// Two datagrams sent, the first received after 20 ms.
fn measured() -> Measurements {
    let node = |n| NodeId::new(n).expect("an ID");
    let at = Duration::from_millis;
    let rows = vec![
        Datagram {
            t: at(1_000),
            event: DatagramEvent::Sent {
                to: Destination::Node(node(4)),
            },
            sender: node(1),
            seq: 0,
            bytes: 64,
        },
        Datagram {
            t: at(1_020),
            event: DatagramEvent::Received {
                by: node(4),
                sent: at(1_000),
            },
            sender: node(1),
            seq: 0,
            bytes: 64,
        },
        Datagram {
            t: at(1_040),
            event: DatagramEvent::Sent {
                to: Destination::Node(node(4)),
            },
            sender: node(1),
            seq: 1,
            bytes: 64,
        },
    ];
    Measurements {
        end: Duration::from_secs(60),
        flows: [(
            FlowName::try_from("p".to_owned()).expect("a name"),
            FlowRecords::Datagrams(rows),
        )]
        .into(),
        ..Measurements::default()
    }
}

#[test]
fn the_report_has_a_row_per_threshold_with_its_value_samples_verdict_and_reason() {
    let tmp = tempfile::tempdir().expect("a directory");
    let run = run(tmp.path());
    let measured = measured();
    let judgements = verdict::judge(&run, run.asserts(), &measured).expect("judged");
    let out = tmp.path().join("run/report");
    let file = write(&out, &judgements).expect("written");
    assert_eq!(file, out.join("asserts.csv"));
    assert_eq!(
        fs::read_to_string(&file).expect("the report"),
        "assert,metric,threshold,value,samples,verdict,reason\n\
         arrives,delivered,rate >= 0.5,0.5,2,pass,\"rate = 0.5, >= 0.5\"\n\
         arrives,delivered,count == 2,2,2,pass,\"count = 2, == 2\"\n\
         delay-s-2,delay_s,p(95) < 0.01,0.02,1,fail,\"p(95) = 0.02, not < 0.01\"\n\
         gap-s-3,gap_s,max < 1,,0,no-data,no samples in the window\n"
    );
    let again = write(&out, &judgements);
    assert!(
        matches!(&again, Err(OutputError::NotEmpty(p)) if *p == out),
        "{again:?}"
    );
    let mut summary = String::new();
    write_summary(&mut summary, &judgements, "the scenario's duration elapsed").expect("written");
    assert_eq!(
        summary,
        "asserts (the scenario's duration elapsed):\n  \
         pass     arrives    rate = 0.5, >= 0.5  (2 samples)\n  \
         pass     arrives    count = 2, == 2  (2 samples)\n  \
         FAIL     delay-s-2  p(95) = 0.02, not < 0.01  (1 samples)\n  \
         NO DATA  gap-s-3    no samples in the window  (0 samples)\n\
         1 of 3 asserts held\n"
    );
}

#[test]
fn a_run_without_asserts_has_a_report_of_its_header_alone() {
    let tmp = tempfile::tempdir().expect("a directory");
    let file = write(&tmp.path().join("report"), &[]).expect("written");
    assert_eq!(
        fs::read_to_string(file).expect("the report"),
        "assert,metric,threshold,value,samples,verdict,reason\n"
    );
    let mut summary = String::new();
    write_summary(&mut summary, &[], "stopped").expect("written");
    assert_eq!(summary, "no asserts\n");
}
