// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a run's report.

use std::time::Duration;

use insta::assert_snapshot;
use skein_common::testing::{ms, node_id};
use skein_sim_model::ids::Link;
use skein_sim_model::records::{
    Acted, Datagram, DatagramEvent, Destination, FlowRecords, Measurements,
};
use skein_sim_model::scenario::{EventKind, FlowName, Scenario};
use skein_sim_model::testing::{node_count, static_node};
use skein_sim_model::verdict::{self, Fitting};

use super::*;
use crate::output::columns::header;
use crate::provenance::{Fact, FactName, Provenance};

/// A run of two nodes with a probe from 1 to 4 and three asserts on it: one that holds, one that
/// does not, and one without samples.
fn run() -> Run {
    let eud = "eud = { attached = true }\n";
    let text = format!(
        "name = \"s\"\nduration_s = 60\nseed = 1\n{}{eud}{}{eud}\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 4\n\
         [[assert]]\nname = \"arrives\"\nmetric = \"delivered\"\nflow = \"p\"\n\
         thresholds = [\"rate >= 0.5\", \"count == 2\"]\n\
         [[assert]]\nmetric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"p(95) < 0.01\"]\n\
         [[assert]]\nmetric = \"gap_s\"\nflow = \"p\"\nreceiver = 1\nthresholds = [\"max < 1\"]\n",
        static_node(1, 0.0),
        static_node(4, 100.0),
    );
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .default_run()
        .clone()
}

/// Two datagrams sent, the first received after 20 ms.
fn measured() -> Measurements {
    let rows = vec![
        Datagram {
            t: ms(1_000),
            event: DatagramEvent::Sent {
                to: Destination::Node(node_id(4)),
            },
            sender: node_id(1),
            seq: 0,
            bytes: 64,
        },
        Datagram {
            t: ms(1_020),
            event: DatagramEvent::Received {
                by: node_id(4),
                sent: ms(1_000),
            },
            sender: node_id(1),
            seq: 0,
            bytes: 64,
        },
        Datagram {
            t: ms(1_040),
            event: DatagramEvent::Sent {
                to: Destination::Node(node_id(4)),
            },
            sender: node_id(1),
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
        nodes: node_count(2),
        skein_sim: "0.0.0".to_owned(),
        provenance: Some(Provenance::from_fn(|name| match name {
            FactName::Revision => Fact::Unknown("no configurationRevision".to_owned()),
            FactName::Nixos => Fact::Known("26.11.20261203.dd3cfca".to_owned()),
            FactName::Kernel => Fact::Known("6.18.66".to_owned()),
            FactName::BatmanAdv => Fact::Known("2025.4".to_owned()),
            FactName::FastRepair => Fact::Unknown("no such file | none".to_owned()),
        })),
        start: Some("2026-12-22T18:30:05.25Z".parse().expect("a time")),
        ending: Some(Ok(RunEnding::Elapsed)),
    }
}

/// A cut of link 1–4 at 1.01 s, and a radar on node 4's `mesh5` at 2 s.
fn events() -> Vec<PlayedEvent> {
    vec![
        PlayedEvent {
            at: Duration::from_millis(1_010),
            kind: EventKind::LinkCut,
            on: Acted::Link(Link::new(node_id(1), node_id(4)).expect("two nodes")),
            band: None,
        },
        PlayedEvent {
            at: Duration::from_secs(2),
            kind: EventKind::Radar,
            on: Acted::Node(node_id(4)),
            band: Some(skein_common::radio::Band::Mesh5),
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
        ending: RunEnding::Elapsed,
        judgements,
        events,
    }
}

#[test]
fn the_report_has_a_row_per_threshold_with_its_value_samples_verdict_and_reason() {
    let tmp = tempfile::tempdir().expect("a directory");
    let run = run();
    let measured = measured();
    let judgements = verdict::judge(Fitting::own(&run), &measured).expect("judged");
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
    write_summary(&mut summary, &judgements, RunEnding::Elapsed).expect("written");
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

/// `record` as it is written: its texts borrowed.
fn borrowed(record: &AssertRecord<String>) -> AssertRecord<&str> {
    AssertRecord {
        assert: &record.assert,
        metric: &record.metric,
        threshold: record.threshold.clone(),
        value: record.value.clone(),
        samples: record.samples,
        verdict: &record.verdict,
        reason: record.reason.clone(),
    }
}

#[test]
fn the_reports_rows_read_back_as_the_records_it_wrote() {
    let tmp = tempfile::tempdir().expect("a directory");
    let run = run();
    let measured = measured();
    let judgements = verdict::judge(Fitting::own(&run), &measured).expect("judged");
    let recorded = recorded();
    let out = tmp.path().join("report");
    let written = write(&out, &report(&run, &recorded, &judgements, &[])).expect("written");
    let mut reader = csv::Reader::from_path(&written.asserts).expect("the report");
    assert_eq!(
        reader.headers().expect("a header"),
        columns::<AssertRecord<String>>().expect("a record")
    );
    let read: Vec<AssertRecord<String>> = reader
        .deserialize()
        .collect::<Result<_, _>>()
        .expect("its rows");
    assert_eq!(
        read.iter().map(borrowed).collect::<Vec<_>>(),
        records(&judgements).collect::<Vec<_>>()
    );
    assert_eq!(read.len(), 4, "a row per threshold");
}

#[test]
fn report_md_says_the_run_what_it_ran_on_its_verdicts_events_and_each_assert_with_its_plot() {
    let tmp = tempfile::tempdir().expect("a directory");
    let run = run();
    let measured = measured();
    let judgements = verdict::judge(Fitting::own(&run), &measured).expect("judged");
    let (recorded, events) = (recorded(), events());
    let out = tmp.path().join("report");
    let written = write(&out, &report(&run, &recorded, &judgements, &events)).expect("written");
    let markdown = fs::read_to_string(&written.markdown).expect("report.md");
    // insta compares a text without its trailing whitespace and with CRLF as LF, and should that
    // differ, also without the line breaks and the `---` line it starts with
    // (`SnapshotContents::eq`: `matches_latest`, then `matches_legacy`); what they leave out is
    // checked here.
    assert_eq!(
        markdown.trim_end().replace("\r\n", "\n") + "\n",
        markdown,
        "LF line ends, one at the end"
    );
    assert!(
        !markdown.starts_with(['\n', '\r']) && !markdown.starts_with("---\n"),
        "a line break or `---` line before the first line:\n{markdown}"
    );
    assert_snapshot!("report.md", markdown);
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
    let run = run();
    let recorded = Recorded {
        provenance: None,
        start: None,
        ..recorded()
    };
    let out = tmp.path().join("report");
    let written = write(&out, &report(&run, &recorded, &[], &[])).expect("written");
    assert_eq!(
        fs::read_to_string(written.asserts).expect("the report"),
        format!("{}\n", header::<AssertRecord<String>>())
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
    write_summary(&mut summary, &[], RunEnding::Stopped { after: ms(4_500) }).expect("written");
    assert_eq!(summary, "no asserts\n");
}
