// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-sim compare` (ADR-173) on runs' directories made as `run` leaves them, with a probe's
//! file written by hand: each run put in its variant, the comparisons judged, the report and the
//! exit status.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use skein_sim::output::{RunDir, RunEnding};
use skein_sim_model::scenario::Scenario;

use self::common::{Outcome, fresh, skein_sim};

mod common;

/// The header of a run's `events.csv`, a file of one run without events.
const EVENTS_HEADER: &str = "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n";

/// The scenario `name` with `seed`: nodes 1 and 4 with EUDs, a probe from 1 to 4 for its 10 s,
/// and `more` after it.
fn scenario_text(name: &str, seed: u64, more: &str) -> String {
    format!(
        "name = \"{name}\"\nduration_s = 10\nseed = {seed}\n\
         [[nodes]]\nid = 1\ntrajectory = {{ kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }}\n\
         eud = {{ attached = true }}\n\
         [[nodes]]\nid = 4\ntrajectory = {{ kind = \"static\", pos = [100.0, 0.0], height_m = 1.5 }}\n\
         eud = {{ attached = true }}\n\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 4\n{more}"
    )
}

/// The comparison file in `dir`: variants `fast` (`repair-fast`) and `stock` (`repair-stock`),
/// whose scenario files of seed 1 it writes beside it, and `compares`.
fn comparison_file(dir: &Path, compares: &str) -> PathBuf {
    for (variant, scenario) in [("fast", "repair-fast"), ("stock", "repair-stock")] {
        let text = scenario_text(scenario, 1, "");
        fs::write(dir.join(format!("{variant}.toml")), text).expect("a scenario");
    }
    let path = dir.join("repair.toml");
    let text = format!(
        "name = \"repair\"\n[variants]\n\
         fast = {{ scenario = \"fast.toml\" }}\nstock = {{ scenario = \"stock.toml\" }}\n{compares}"
    );
    fs::write(&path, text).expect("the comparison file");
    path
}

/// Fast repair's median delay below stock's.
const FASTER: &str = "[[compare]]\nname = \"faster\"\nmetric = \"delay_s\"\nflow = \"p\"\n\
     aggregation = \"med\"\nvariant = \"fast\"\nbaselines = [\"stock\"]\n\
     thresholds = [\"ratio < 1\"]\n";

/// The directory `<dir>/<scenario>-<seed>` of a run of `scenario` with `seed` that ended as
/// `ending`, as `run` leaves it: ten probes, each received `delay_ms` after it was sent.
fn run_dir(
    dir: &Path,
    scenario: &str,
    seed: u64,
    delay_ms: u32,
    ending: Option<Result<RunEnding, &str>>,
) -> PathBuf {
    let name = format!("{scenario}-{seed}");
    let file = dir.join(format!("{name}.toml"));
    fs::write(&file, scenario_text(scenario, seed, "")).expect("the scenario");
    let loaded = Scenario::load(&file).expect("valid");
    let run = RunDir::create(dir.join(&name), &loaded, loaded.default_run()).expect("made");
    let mut rows = String::from("t_s,event,sender,receiver,seq,bytes,sent_s\n");
    for seq in 0..10 {
        writeln!(rows, "{seq}.000000,sent,1,4,{seq},64,").expect("a row");
        writeln!(
            rows,
            "{seq}.{:06},received,1,4,{seq},64,{seq}.000000",
            delay_ms.saturating_mul(1000)
        )
        .expect("a row");
    }
    fs::write(run.path().join("flows/p.csv"), rows).expect("the probe's file");
    fs::write(run.path().join("events.csv"), EVENTS_HEADER).expect("the events");
    if let Some(ending) = ending {
        run.record_end(ending).expect("recorded");
    }
    run.path().to_owned()
}

/// Three runs of each variant, seeds 1–3: fast repair's probes delayed 10, 12 and 9 ms, stock's 30,
/// 33 and 28 ms.
fn runs(dir: &Path) -> Vec<PathBuf> {
    let ended = Some(Ok(RunEnding::Elapsed));
    [(1, 10, 30), (2, 12, 33), (3, 9, 28)]
        .into_iter()
        .flat_map(|(seed, fast, stock)| {
            [
                run_dir(dir, "repair-fast", seed, fast, ended),
                run_dir(dir, "repair-stock", seed, stock, ended),
            ]
        })
        .collect()
}

/// `skein-sim compare FILE RUN… --out OUT`.
fn compare(file: &Path, runs: &[PathBuf], out: &Path) -> Outcome {
    let mut args = vec![PathBuf::from("compare"), file.to_owned()];
    args.extend(runs.iter().cloned());
    args.extend([PathBuf::from("--out"), out.to_owned()]);
    skein_sim(args)
}

#[test]
fn compare_judges_each_variants_runs_by_seed_into_its_report_and_exits_0_when_they_hold() {
    let dir = fresh("compare-holds");
    let file = comparison_file(&dir, FASTER);
    let runs = runs(&dir);
    let out = dir.join("compared");
    let Outcome {
        code,
        stdout,
        stderr,
    } = compare(&file, &runs, &out);
    assert_eq!((code, stderr.as_str()), (Some(0), ""), "{stdout}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines[..2],
        [
            "repair: 6 runs compared",
            "comparisons (6 runs: 3 of fast, 3 of stock):"
        ]
    );
    assert!(
        lines[2].starts_with("  pass      faster against stock  ratio = 0.3"),
        "{stdout}"
    );
    assert!(stdout.contains("1 of 1 comparisons held\n"), "{stdout}");
    assert!(stdout.ends_with(&format!(
        "verdicts in {}\nreport in {}\n",
        out.join("compare.csv").display(),
        out.join("report.md").display()
    )));
    let csv = fs::read_to_string(out.join("compare.csv")).expect("the verdicts");
    let first = csv.lines().nth(1).expect("a row");
    assert!(
        first.starts_with("faster,delay_s,med,fast,stock,ratio,3,"),
        "{csv}"
    );
    assert!(first.contains(",t,ratio < 1,pass,"), "{csv}");
    let markdown = fs::read_to_string(out.join("report.md")).expect("report.md");
    for line in [
        "# repair: 1 of 1 comparisons held\n",
        "| `fast` | `repair-fast` | `fast.toml` | 3 | 1, 2, 3 |\n",
        "| 2 | 0.012 | 0.033 | 0.3636 | -0.021 |\n",
        "![The plot of faster](plots/faster.svg)\n",
    ] {
        assert!(markdown.contains(line), "{line}in:\n{markdown}");
    }
    let svg = fs::read_to_string(out.join("plots/faster.svg")).expect("the plot");
    assert!(svg.starts_with("<svg "), "{svg}");

    // A report is never written over.
    let Outcome { code, stderr, .. } = compare(&file, &runs, &out);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("exists and is not empty"), "{stderr}");
}

#[test]
fn compare_exits_1_when_a_comparison_fails_or_is_inconclusive() {
    let dir = fresh("compare-broken");
    let compares = FASTER.replace("ratio < 1", "ratio < 0.3")
        + &FASTER
            .replace("faster", "much-faster")
            .replace("ratio < 1", "difference < -0.02");
    let file = comparison_file(&dir, &compares);
    let runs = runs(&dir);
    let Outcome { code, stdout, .. } = compare(&file, &runs, &dir.join("compared"));
    assert_eq!(code, Some(1), "{stdout}");
    assert!(
        stdout.contains("  FAIL          faster against stock"),
        "{stdout}"
    );
    assert!(
        stdout.contains("  INCONCLUSIVE  much-faster against stock"),
        "{stdout}"
    );
    assert!(stdout.contains("0 of 2 comparisons held\n"), "{stdout}");
}

#[test]
fn compare_exits_1_without_enough_pairs() {
    let dir = fresh("compare-too-few");
    let file = comparison_file(&dir, FASTER);
    let mut runs = runs(&dir);
    runs.truncate(4);
    let Outcome { code, stdout, .. } = compare(&file, &runs, &dir.join("compared"));
    assert_eq!(code, Some(1), "{stdout}");
    assert!(
        stdout.contains("  NO DATA   faster against stock  2 pairs of runs, at least 3 needed"),
        "{stdout}"
    );
}

#[test]
fn compare_refuses_a_run_of_no_variant() {
    let dir = fresh("compare-no-variant");
    let file = comparison_file(&dir, FASTER);
    let mut runs = runs(&dir);
    let other = run_dir(&dir, "repair-other", 1, 10, Some(Ok(RunEnding::Elapsed)));
    runs.push(other.clone());
    let Outcome { code, stderr, .. } = compare(&file, &runs, &dir.join("compared"));
    assert_eq!(code, Some(2), "{stderr}");
    assert_eq!(
        stderr,
        format!(
            "skein-sim: the run in {}: its scenario repair-other is no variant's in repair\n",
            other.display()
        )
    );
}

#[test]
fn compare_refuses_a_second_run_of_a_variant_with_one_seed() {
    let dir = fresh("compare-seed-twice");
    let file = comparison_file(&dir, FASTER);
    let mut runs = runs(&dir);
    let again = dir.join("again");
    fs::create_dir(&again).expect("a directory");
    let twice = run_dir(&again, "repair-fast", 2, 10, Some(Ok(RunEnding::Elapsed)));
    runs.push(twice.clone());
    let Outcome { code, stderr, .. } = compare(&file, &runs, &dir.join("compared"));
    assert_eq!(code, Some(2), "{stderr}");
    assert_eq!(
        stderr,
        format!(
            "skein-sim: {} is a second run of variant fast with seed 2: a seed pairs one run of \
             each variant\n",
            twice.display()
        )
    );
}

#[test]
fn compare_refuses_a_run_that_failed_or_has_not_ended() {
    let dir = fresh("compare-unended");
    let file = comparison_file(&dir, FASTER);
    for (name, ending, why) in [
        (
            "failed",
            Some(Err("run-medium-stopped")),
            "the run failed (run-medium-stopped)",
        ),
        ("running", None, "the run has not ended"),
    ] {
        let sub = dir.join(name);
        fs::create_dir(&sub).expect("a directory");
        let mut runs = runs(&sub);
        runs.push(run_dir(&sub, "repair-fast", 4, 10, ending));
        let Outcome { code, stderr, .. } = compare(&file, &runs, &sub.join("compared"));
        assert_eq!(code, Some(2), "{stderr}");
        assert!(stderr.starts_with(&format!("skein-sim: {why}")), "{stderr}");
    }
}

#[test]
fn compare_refuses_a_run_whose_flows_are_not_its_variants() {
    let dir = fresh("compare-misfit");
    let file = comparison_file(&dir, FASTER);
    let mut runs = runs(&dir);
    let sub = dir.join("misfit");
    fs::create_dir(&sub).expect("a directory");
    let path = sub.join("repair-fast.toml");
    let more = "[[traffic]]\nkind = \"probe\"\nname = \"q\"\nfrom = 4\nto = 1\n";
    fs::write(&path, scenario_text("repair-fast", 4, more)).expect("the scenario");
    let loaded = Scenario::load(&path).expect("valid");
    let misfit = RunDir::create(sub.join("run"), &loaded, loaded.default_run()).expect("made");
    misfit.record_end(Ok(RunEnding::Elapsed)).expect("recorded");
    runs.push(misfit.path().to_owned());
    let Outcome { code, stderr, .. } = compare(&file, &runs, &dir.join("compared"));
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("cannot be compared as a run of variant fast: its flows are not the run's"),
        "{stderr}"
    );
}

#[test]
fn compare_refuses_a_run_that_lasted_another_time_than_its_variants() {
    let dir = fresh("compare-duration");
    let file = comparison_file(&dir, FASTER);
    let mut runs = runs(&dir);
    let sub = dir.join("longer");
    fs::create_dir(&sub).expect("a directory");
    let path = sub.join("repair-fast.toml");
    let text = scenario_text("repair-fast", 4, "").replace("duration_s = 10", "duration_s = 20");
    fs::write(&path, text).expect("the scenario");
    let loaded = Scenario::load(&path).expect("valid");
    let longer = RunDir::create(sub.join("run"), &loaded, loaded.default_run()).expect("made");
    longer.record_end(Ok(RunEnding::Elapsed)).expect("recorded");
    runs.push(longer.path().to_owned());
    let Outcome { code, stderr, .. } = compare(&file, &runs, &dir.join("compared"));
    assert_eq!(code, Some(2), "{stderr}");
    assert_eq!(
        stderr,
        format!(
            "skein-sim: the run in {} cannot be compared as a run of variant fast: it lasted 20 s, \
             and the variant's runs last 10 s\n",
            longer.path().display()
        )
    );
}

#[test]
fn compare_refuses_an_invalid_comparison_file_with_each_problem_at_its_place() {
    let dir = fresh("compare-invalid");
    let file = comparison_file(&dir, &FASTER.replace("[\"stock\"]", "[]"));
    let Outcome { code, stderr, .. } = compare(&file, &runs(&dir), &dir.join("compared"));
    assert_eq!(code, Some(2), "{stderr}");
    let path = file.display();
    assert_eq!(
        stderr,
        format!(
            "{path}:4:9: variant stock is compared by no [[compare]]\n\
             {path}:5:1: the list of baselines is empty\n"
        )
    );
}
