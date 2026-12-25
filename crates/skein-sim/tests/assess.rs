// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-sim assess` (ADR-127, ADR-135) on a run's directory made as `run` leaves it, with a
//! flow's file written by hand: the verdicts, the report and the exit status.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use skein_sim::output::{RunDir, RunEnding};
use skein_sim_model::scenario::Scenario;

/// Nodes 1 and 4 with EUDs, a probe from 1 to 4 for the run's 10 s, then `asserts`.
fn scenario_text(flow: &str, asserts: &str) -> String {
    format!(
        "name = \"assessed\"\nduration_s = 10\nseed = 1\n\
         [[nodes]]\nid = 1\ntrajectory = {{ kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }}\n\
         eud = {{ attached = true }}\n\
         [[nodes]]\nid = 4\ntrajectory = {{ kind = \"static\", pos = [100.0, 0.0], height_m = 1.5 }}\n\
         eud = {{ attached = true }}\n\
         [[traffic]]\nkind = \"probe\"\nname = \"{flow}\"\nfrom = 1\nto = 4\n{asserts}"
    )
}

const ASSERTS: &str = "[[assert]]\nname = \"arrives\"\nmetric = \"delivered\"\nflow = \"p\"\n\
     thresholds = [\"rate >= 0.9\"]\n\
     [[assert]]\nname = \"quick\"\nmetric = \"delay_s\"\nflow = \"p\"\n\
     thresholds = [\"p(95) < 0.05\"]\n";

/// A fresh directory of the target's temporary directory.
fn fresh(test_name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test_name);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("an earlier run's directory");
    }
    fs::create_dir_all(&dir).expect("test directory");
    dir
}

/// The directory of a run of [`ASSERTS`]'s scenario in `dir`, as `run` leaves it once it ended so:
/// the probe's ten datagrams, each received 10 ms after it was sent but the last, which was lost.
fn run_dir(dir: &Path, ending: Option<RunEnding>) -> RunDir {
    run_dir_of(dir, ASSERTS, ending)
}

/// [`run_dir`] of a scenario with `asserts`.
fn run_dir_of(dir: &Path, asserts: &str, ending: Option<RunEnding>) -> RunDir {
    let file = dir.join("assessed.toml");
    fs::write(&file, scenario_text("p", asserts)).expect("the scenario");
    let scenario = Scenario::load(&file).expect("valid");
    let run_dir =
        RunDir::create(dir.join("run"), &scenario, &scenario.default_run()).expect("made");
    let mut rows = String::from("t_s,event,sender,receiver,seq,bytes,sent_s\n");
    for seq in 0..10 {
        writeln!(rows, "{seq}.000000,sent,1,4,{seq},64,").expect("a row");
        if seq < 9 {
            writeln!(rows, "{seq}.010000,received,1,4,{seq},64,{seq}.000000").expect("a row");
        }
    }
    fs::write(run_dir.path().join("flows/p.csv"), rows).expect("the probe's file");
    // No events: the header alone, as a run without any leaves it.
    fs::write(
        run_dir.path().join("events.csv"),
        "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n",
    )
    .expect("the events");
    if let Some(ending) = ending {
        run_dir.record_end(ending).expect("recorded");
    }
    run_dir
}

/// `skein-sim` with `args`: its exit status, stdout and stderr.
fn skein_sim(args: &[&Path]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
        .args(args)
        .output()
        .expect("skein-sim runs");
    (
        out.status.code(),
        String::from_utf8(out.stdout).expect("UTF-8"),
        String::from_utf8(out.stderr).expect("UTF-8"),
    )
}

#[test]
fn assess_judges_a_runs_asserts_into_its_report_and_exits_0_when_they_hold() {
    let dir = fresh("assess-holds");
    let run = run_dir(&dir, Some(RunEnding::Elapsed));
    // An event no assert follows: the report lists it all the same.
    fs::write(
        run.path().join("events.csv"),
        "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n\
         1.500000,link_cut,1,4,,20,,,,4,\n",
    )
    .expect("the events");
    let (code, out, err) = skein_sim(&[Path::new("assess"), run.path()]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    let report = run.path().join("report/asserts.csv");
    assert_eq!(
        out,
        format!(
            "assessed: the scenario's duration elapsed\n\
             asserts (the scenario's duration elapsed):\n  \
             pass     arrives  rate = 0.9, >= 0.9  (10 samples)\n  \
             pass     quick    p(95) = 0.01, < 0.05  (9 samples)\n\
             2 of 2 asserts held\n\
             verdicts in {}\n\
             report in {}\n",
            report.display(),
            report.with_file_name("report.md").display()
        )
    );
    assert_eq!(
        fs::read_to_string(&report).expect("the report"),
        "assert,metric,threshold,value,samples,verdict,reason\n\
         arrives,delivered,rate >= 0.9,0.9,10,pass,\"rate = 0.9, >= 0.9\"\n\
         quick,delay_s,p(95) < 0.05,0.01,9,pass,\"p(95) = 0.01, < 0.05\"\n"
    );
    let markdown = fs::read_to_string(report.with_file_name("report.md")).expect("report.md");
    for line in [
        "# assessed: 2 of 2 asserts held\n",
        "| [quick](#quick) | `delay_s` | `p(95) < 0.05` | 0.01 | 9 | pass |\n",
        "| 1.52 | `link_cut` | link 1–4 |  |\n",
        "| Flake revision | not recorded: run.toml has none |\n",
        "![The plot of arrives](plots/arrives.svg)\n",
        "![The plot of quick](plots/quick.svg)\n",
    ] {
        assert!(markdown.contains(line), "{line}in:\n{markdown}");
    }
    for plot in ["arrives", "quick"] {
        let svg =
            fs::read_to_string(report.with_file_name(format!("plots/{plot}.svg"))).expect("a plot");
        assert!(svg.starts_with("<svg "), "{plot}: {svg}");
    }

    // A report is never written over: again, into another directory.
    let (code, _, err) = skein_sim(&[Path::new("assess"), run.path()]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("exists and is not empty"), "{err}");
    let elsewhere = dir.join("again");
    let (code, _, err) = skein_sim(&[
        Path::new("assess"),
        run.path(),
        Path::new("--out"),
        &elsewhere,
    ]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(elsewhere.join("asserts.csv").exists());
}

#[test]
fn assess_exits_1_when_another_scenarios_assert_does_not_hold_and_2_when_it_cannot_judge() {
    let dir = fresh("assess-breaks");
    let run = run_dir(&dir, Some(RunEnding::Elapsed));
    let stricter = dir.join("stricter.toml");
    fs::write(
        &stricter,
        scenario_text(
            "p",
            "[[assert]]\nmetric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"max < 0.005\"]\n",
        ),
    )
    .expect("written");
    let (code, out, err) = skein_sim(&[Path::new("check"), &stricter]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(
        out.ends_with("asserts:\n  delay-s-1: delay_s of flow p: max < 0.005\n"),
        "{out}"
    );
    let (code, out, err) = skein_sim(&[
        Path::new("assess"),
        run.path(),
        Path::new("--scenario"),
        &stricter,
    ]);
    assert_eq!((code, err.as_str()), (Some(1), ""), "{out}");
    assert!(
        out.contains(
            "  FAIL     delay-s-1  max = 0.01, not < 0.005  (9 samples)\n0 of 1 asserts held\n"
        ),
        "{out}"
    );

    let renamed = dir.join("renamed.toml");
    fs::write(&renamed, scenario_text("q", "")).expect("written");
    let (code, _, err) = skein_sim(&[
        Path::new("assess"),
        run.path(),
        Path::new("--scenario"),
        &renamed,
        Path::new("--out"),
        &dir.join("renamed"),
    ]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("its flows are not the run's"), "{err}");
}

#[test]
fn a_stopped_run_is_judged_until_its_stop_and_one_that_did_not_end_is_not_judged() {
    let dir = fresh("assess-stopped");
    let after = std::time::Duration::from_millis(4_500);
    let run = run_dir(&dir, Some(RunEnding::Stopped { after }));
    let (code, out, err) = skein_sim(&[Path::new("assess"), run.path()]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    // Sent before 4.5 s: five datagrams, all received.
    assert!(
        out.contains("stopped at 4.5 s: no samples after it")
            && out.contains("rate = 1, >= 0.9  (5 samples)"),
        "{out}"
    );

    let dir = fresh("assess-not-ended");
    let run = run_dir(&dir, None);
    let (code, _, err) = skein_sim(&[Path::new("assess"), run.path()]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("the run has not ended"), "{err}");
}

#[test]
fn a_runs_routes_are_judged_from_its_originators_file() {
    let dir = fresh("assess-routes");
    let run = run_dir_of(
        &dir,
        "[[assert]]\nname = \"formed\"\nmetric = \"formation_s\"\nthresholds = [\"max == 2\"]\n\
         [[assert]]\nname = \"no-loops\"\nmetric = \"looped\"\nthresholds = [\"rate == 0\"]\n\
         [[assert]]\nname = \"cut\"\nmetric = \"route_switch_s\"\nevent = \"link_cut\"\n\
         thresholds = [\"count == 1\"]\n",
        Some(RunEnding::Elapsed),
    );
    // Node 1 routes to node 4 from 1 s, node 4 to node 1 from 2 s; the cut at 1.5 s takes node 1's
    // route, which has nowhere else to go.
    fs::write(
        run.path().join("events.csv"),
        "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n\
         1.500000,link_cut,1,4,,0,,,,4,\n",
    )
    .expect("the events");
    fs::write(
        run.path().join("metrics/originators.csv"),
        "t_s,node,originator,originator_node,next_hop,next_hop_node,band,throughput_mbps,\
         last_seen_ms\n\
         1.000000,1,02:73:00:04:00:24,4,02:73:00:04:00:24,4,mesh24,10.000,100\n\
         2.000000,4,02:73:00:01:00:24,1,02:73:00:01:00:24,1,mesh24,10.000,100\n",
    )
    .expect("the routes");
    let (code, out, err) = skein_sim(&[Path::new("assess"), run.path()]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    assert!(
        out.contains("pass     formed    max = 2, == 2  (2 samples)")
            && out.contains("pass     no-loops  rate = 0, == 0  (4 samples)")
            && out.contains("pass     cut       count = 1, == 1  (1 samples)"),
        "{out}"
    );
    // Without a switch among the asserts, the routes are read all the same.
    let tables_only = dir.join("tables-only.toml");
    fs::write(
        &tables_only,
        scenario_text(
            "p",
            "[[assert]]\nmetric = \"formation_s\"\nthresholds = [\"max == 2\"]\n\
             [[assert]]\nmetric = \"looped\"\nthresholds = [\"count == 4\"]\n",
        ),
    )
    .expect("written");
    let (code, out, err) = skein_sim(&[
        Path::new("assess"),
        run.path(),
        Path::new("--scenario"),
        &tables_only,
        Path::new("--out"),
        &dir.join("tables-only"),
    ]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    assert!(out.contains("2 of 2 asserts held"), "{out}");
}

#[test]
fn a_runs_links_channels_and_airtime_are_judged_from_its_metrics() {
    let dir = fresh("assess-radio");
    let run = run_dir_of(
        &dir,
        "[[assert]]\nname = \"peered\"\nmetric = \"peers\"\nband = \"mesh5\"\n\
         thresholds = [\"min == 1\"]\n\
         [[assert]]\nname = \"on\"\nmetric = \"on_channel\"\nthresholds = [\"rate == 1\"]\n\
         [[assert]]\nname = \"pair\"\nmetric = \"channel_mhz\"\nband = \"mesh5\"\n\
         thresholds = [\"max == 5660\"]\n\
         [[assert]]\nname = \"moved\"\nmetric = \"channel_move_s\"\nthresholds = [\"count == 1\"]\n\
         [[assert]]\nname = \"unfragmented\"\nmetric = \"frames\"\ncategory = \"fragment\"\n\
         thresholds = [\"max == 0\", \"count == 2\"]\n\
         [[assert]]\nname = \"beacons\"\nmetric = \"frames\"\ncategory = \"beacon\"\nnode = 4\n\
         thresholds = [\"max == 3\"]\n",
        Some(RunEnding::Elapsed),
    );
    let metrics = run.path().join("metrics");
    // Node 4 on 5660 MHz with node 1 as its peer, and a radar it does not move from before the
    // run's end; a fragment-free second on each band.
    fs::write(
        metrics.join("interfaces.csv"),
        "t_s,node,band,frequency_mhz,width,center1_mhz\n\
         1.000000,4,mesh5,5660,40,5670\n\
         2.000000,4,mesh5,5660,40,5670\n",
    )
    .expect("the interfaces");
    fs::write(
        metrics.join("stations.csv"),
        "t_s,node,band,station,station_node,plink,signal_dbm,signal_avg_dbm,expected_mbps,\
         tx_bitrate_mbps,rx_bitrate_mbps,inactive_ms,tx_packets,tx_retries,tx_failed,rx_packets\n\
         1.000100,4,mesh5,02:73:00:01:00:05,1,ESTAB,-61,-62,52.031,144.0,,40,10,1,0,12\n\
         2.000100,4,mesh5,02:73:00:01:00:05,1,ESTAB,-61,-62,52.031,144.0,,40,10,1,0,12\n",
    )
    .expect("the stations");
    fs::write(
        run.path().join("events.csv"),
        "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n\
         1.500000,radar,4,,mesh5,0,,,,,\n",
    )
    .expect("the events");
    fs::write(
        metrics.join("channel.csv"),
        "t_s,band,frames,busy_us,busy_pct,control_us,control_pct,flood_us,flood_pct,missed\n\
         1.000000,mesh24,3,300,0.0300,300,0.0300,0,0.0000,0\n\
         1.000000,mesh5,0,0,0.0000,0,0.0000,0,0.0000,0\n",
    )
    .expect("the channel");
    fs::write(
        metrics.join("airtime.csv"),
        "t_s,band,node,category,frames,tries,bytes,airtime_us\n\
         1.000000,mesh24,4,beacon,3,3,600,300\n",
    )
    .expect("the airtime");
    let (code, out, err) = skein_sim(&[Path::new("assess"), run.path()]);
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    assert!(out.contains("6 of 6 asserts held"), "{out}");
}
