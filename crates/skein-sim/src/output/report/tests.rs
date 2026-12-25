// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a run's report.

use std::time::Duration;

use skein_common::identity::NodeId;
use skein_sim_model::ids::Link;
use skein_sim_model::records::{
    Acted, Datagram, DatagramEvent, Destination, FlowRecords, Measurements,
};
use skein_sim_model::scenario::{EventKind, FlowName, Scenario};
use skein_sim_model::verdict;

use super::*;
use crate::output::Ended;
use crate::provenance::{Fact, Provenance};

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

/// `run.toml` of a run that started at 18:30:05.25 UTC and whose duration elapsed, on a simhost
/// without a flake revision.
fn recorded() -> Recorded {
    Recorded {
        nodes: 2,
        skein_sim: "0.0.0".to_owned(),
        provenance: Some(Provenance {
            revision: Fact::Unknown("no configurationRevision".to_owned()),
            nixos: Fact::Known("26.11.20261203.dd3cfca".to_owned()),
            kernel: Fact::Known("6.18.66".to_owned()),
            batman_adv: Fact::Known("2025.4".to_owned()),
            fast_repair: Fact::Unknown("no such file | none".to_owned()),
        }),
        start: Some("2026-12-22T18:30:05.25Z".parse().expect("a time")),
        ending: Some(Ended::Elapsed),
    }
}

/// A cut of link 1–4 at 1.01 s, and a radar on node 4's `mesh5` at 2 s.
fn events() -> Vec<PlayedEvent> {
    let node = |n| NodeId::new(n).expect("an ID");
    vec![
        PlayedEvent {
            at: Duration::from_millis(1_010),
            kind: EventKind::LinkCut,
            on: Acted::Link(Link::new(node(1), node(4)).expect("two nodes")),
            band: None,
        },
        PlayedEvent {
            at: Duration::from_secs(2),
            kind: EventKind::Radar,
            on: Acted::Node(node(4)),
            band: Some(skein_common::regulatory::Band::Mesh5),
        },
    ]
}

/// `run`'s report.
fn report<'a>(
    run: &'a Run,
    recorded: &'a Recorded,
    judgements: &'a [Judgement<'a>],
    events: &'a [PlayedEvent],
) -> Report<'a> {
    Report {
        run,
        recorded,
        ending: "the scenario's duration elapsed",
        judgements,
        events,
    }
}

#[test]
fn the_report_has_a_row_per_threshold_with_its_value_samples_verdict_and_reason() {
    let tmp = tempfile::tempdir().expect("a directory");
    let run = run(tmp.path());
    let measured = measured();
    let judgements = verdict::judge(&run, run.asserts(), &measured).expect("judged");
    let recorded = recorded();
    let report = report(&run, &recorded, &judgements, &[]);
    let out = tmp.path().join("run/report");
    let written = write(&out, &report).expect("written");
    assert_eq!(
        written,
        Written {
            asserts: out.join("asserts.csv"),
            markdown: out.join("report.md"),
        }
    );
    assert_eq!(
        fs::read_to_string(&written.asserts).expect("the report"),
        "assert,metric,threshold,value,samples,verdict,reason\n\
         arrives,delivered,rate >= 0.5,0.5,2,pass,\"rate = 0.5, >= 0.5\"\n\
         arrives,delivered,count == 2,2,2,pass,\"count = 2, == 2\"\n\
         delay-s-2,delay_s,p(95) < 0.01,0.02,1,fail,\"p(95) = 0.02, not < 0.01\"\n\
         gap-s-3,gap_s,max < 1,,0,no-data,no samples in the window\n"
    );
    let again = write(&out, &report);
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
fn report_md_says_the_run_what_it_ran_on_its_verdicts_events_and_each_assert_with_its_plot() {
    let tmp = tempfile::tempdir().expect("a directory");
    let run = run(tmp.path());
    let measured = measured();
    let judgements = verdict::judge(&run, run.asserts(), &measured).expect("judged");
    let (recorded, events) = (recorded(), events());
    let out = tmp.path().join("report");
    let written = write(&out, &report(&run, &recorded, &judgements, &events)).expect("written");
    assert_eq!(
        fs::read_to_string(&written.markdown).expect("report.md"),
        "# s: 1 of 3 asserts held\n\
         \n\
         ## Run\n\
         \n\
         | | |\n\
         |---|---|\n\
         | Scenario | `s` |\n\
         | Nodes | 2 |\n\
         | Seed | 1 |\n\
         | Duration | 60 s |\n\
         | Ended | the scenario's duration elapsed |\n\
         | t = 0 | 2026-12-22T18:30:05.25Z |\n\
         \n\
         ## Provenance\n\
         \n\
         | | |\n\
         |---|---|\n\
         | Flake revision | not recorded: no configurationRevision |\n\
         | NixOS | `26.11.20261203.dd3cfca` |\n\
         | Kernel | `6.18.66` |\n\
         | batman-adv | `2025.4` |\n\
         | `fast_repair` (every node) | not recorded: no such file \\| none |\n\
         | skein-sim | `0.0.0` |\n\
         \n\
         ## Verdicts\n\
         \n\
         | Assert | Metric | Threshold | Value | Samples | Verdict |\n\
         |---|---|---|---|---|---|\n\
         | [arrives](#arrives) | `delivered` | `rate >= 0.5` | 0.5 | 2 | pass |\n\
         |  | `delivered` | `count == 2` | 2 | 2 | pass |\n\
         | [delay-s-2](#delay-s-2) | `delay_s` | `p(95) < 0.01` | 0.02 | 1 | **FAIL** |\n\
         | [gap-s-3](#gap-s-3) | `gap_s` | `max < 1` | – | 0 | **NO DATA** |\n\
         \n\
         ## Events\n\
         \n\
         | Started (s) | Event | On | Band |\n\
         |---|---|---|---|\n\
         | 1.01 | `link_cut` | link 1–4 |  |\n\
         | 2 | `radar` | node 4 | `mesh5` |\n\
         \n\
         ## Asserts\n\
         \n\
         ### arrives\n\
         \n\
         `arrives: delivered of flow p: rate >= 0.5, count == 2`\n\
         \n\
         - pass: rate = 0.5, >= 0.5\n\
         - pass: count = 2, == 2\n\
         \n\
         2 samples in its window, from 0 s to 60 s.\n\
         \n\
         ![The plot of arrives](plots/arrives.svg)\n\
         \n\
         ### delay-s-2\n\
         \n\
         `delay-s-2: delay_s of flow p: p(95) < 0.01`\n\
         \n\
         - **FAIL:** p(95) = 0.02, not < 0.01\n\
         \n\
         1 samples in its window, from 0 s to 60 s.\n\
         \n\
         ![The plot of delay-s-2](plots/delay-s-2.svg)\n\
         \n\
         ### gap-s-3\n\
         \n\
         `gap-s-3: gap_s of flow p to node 1: max < 1`\n\
         \n\
         - **NO DATA:** no samples in the window\n\
         \n\
         0 samples in its window, from 0 s to 60 s.\n"
    );
    // A plot for each assert with samples, and none for the one without.
    let mut plots: Vec<String> = fs::read_dir(out.join("plots"))
        .expect("plots/")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    plots.sort();
    assert_eq!(plots, ["arrives.svg", "delay-s-2.svg"]);
    for plot in plots {
        let svg = fs::read_to_string(out.join("plots").join(&plot)).expect("a plot");
        assert!(
            svg.starts_with("<svg ") && svg.trim_end().ends_with("</svg>"),
            "{plot}: {svg}"
        );
    }
}

#[test]
fn a_run_without_asserts_has_a_report_of_its_header_alone() {
    let tmp = tempfile::tempdir().expect("a directory");
    let run = run(tmp.path());
    let recorded = Recorded {
        provenance: None,
        start: None,
        ..recorded()
    };
    let out = tmp.path().join("report");
    let written = write(&out, &report(&run, &recorded, &[], &[])).expect("written");
    assert_eq!(
        fs::read_to_string(written.asserts).expect("the report"),
        "assert,metric,threshold,value,samples,verdict,reason\n"
    );
    let markdown = fs::read_to_string(written.markdown).expect("report.md");
    assert!(
        markdown.starts_with("# s: no asserts\n")
            && markdown.contains("| t = 0 | not recorded |\n")
            && markdown.contains("| Flake revision | not recorded: run.toml has none |\n")
            && markdown.contains("## Verdicts\n\nThe scenario has no asserts.\n")
            && markdown.ends_with("## Events\n\nNone were played.\n"),
        "{markdown}"
    );
    assert!(!out.join("plots").exists(), "no plots without asserts");
    let mut summary = String::new();
    write_summary(&mut summary, &[], "stopped").expect("written");
    assert_eq!(summary, "no asserts\n");
}
