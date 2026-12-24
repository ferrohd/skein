// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a run's directory.

use skein_sim_model::scenario::Scenario;

use super::*;

const SCENARIO: &str = "name = \"two-nodes\"\nduration_s = 90\nseed = 7\n\
    [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
    [[nodes]]\nid = 4\ntrajectory = { kind = \"static\", pos = [100.0, 0.0], height_m = 1.5 }\n";

/// A scenario file in `dir`, and its run.
fn scenario(dir: &Path) -> (PathBuf, Run) {
    let file = dir.join("two-nodes.toml");
    fs::write(&file, SCENARIO).expect("the scenario");
    let run = Scenario::load(&file).expect("valid").default_run();
    (file, run)
}

fn record(dir: &RunDir) -> RunRecord {
    toml::from_str(&fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml"))
        .expect("a record")
}

#[test]
fn a_run_directory_holds_the_scenario_its_record_and_an_empty_flows_directory() {
    let tmp = tempfile::tempdir().expect("a directory");
    let (file, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("runs/two-nodes/1"), &file, &run).expect("made");
    assert_eq!(
        fs::read_to_string(dir.path().join(SCENARIO_TOML)).expect("the copy"),
        SCENARIO
    );
    assert_eq!(
        fs::read_dir(dir.flows()).expect("flows/").count(),
        0,
        "no flow has run yet"
    );
    assert_eq!(
        record(&dir),
        RunRecord {
            scenario: ScenarioName::try_from("two-nodes".to_owned()).expect("a name"),
            seed: 7,
            nodes: 2,
            duration_s: 90.0,
            skein_sim: env!("CARGO_PKG_VERSION").to_owned(),
            start: None,
            ending: None,
        }
    );
}

#[test]
fn the_start_and_the_ending_are_added_to_the_record_and_nothing_is_left_aside() {
    let tmp = tempfile::tempdir().expect("a directory");
    let (file, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &file, &run).expect("made");
    let start: Timestamp = "2026-12-22T18:30:05.25Z".parse().expect("a time");
    dir.record_start(start).expect("recorded");
    dir.record_end(RunEnding::Elapsed).expect("recorded");
    let written = record(&dir);
    assert_eq!(
        (written.start, written.ending.as_deref()),
        (Some(start), Some("elapsed"))
    );
    assert_eq!(
        fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml"),
        format!(
            "scenario = \"two-nodes\"\nseed = 7\nnodes = 2\nduration_s = 90.0\n\
             skein_sim = \"{}\"\nstart = \"2026-12-22T18:30:05.25Z\"\nending = \"elapsed\"\n",
            env!("CARGO_PKG_VERSION")
        )
    );
    let mut files: Vec<String> = fs::read_dir(dir.path())
        .expect("the directory")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    files.sort();
    assert_eq!(files, ["flows", "metrics", "run.toml", "scenario.toml"]);
}

#[test]
fn a_directory_that_holds_anything_is_refused_and_an_empty_one_is_taken() {
    let tmp = tempfile::tempdir().expect("a directory");
    let (file, run) = scenario(tmp.path());
    let taken = tmp.path().join("taken");
    fs::create_dir(&taken).expect("made");
    fs::write(taken.join("notes.txt"), "mine").expect("written");
    let refused = RunDir::create(taken.clone(), &file, &run);
    assert!(
        matches!(&refused, Err(e @ OutputError::NotEmpty(p)) if *p == taken && e.kind() == "output-not-empty"),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_to_string(taken.join("notes.txt")).expect("untouched"),
        "mine"
    );
    let empty = tmp.path().join("empty");
    fs::create_dir(&empty).expect("made");
    assert!(RunDir::create(empty, &file, &run).is_ok());
}

#[test]
fn a_run_goes_by_default_under_its_scenario_at_its_utc_start_to_the_millisecond() {
    let name = ScenarioName::try_from("chain-k".to_owned()).expect("a name");
    for (now, dir) in [
        ("2026-12-22T18:30:05.9996+01:00", "20261222T173005.999Z"),
        ("2026-12-22T17:30:05Z", "20261222T173005.000Z"),
    ] {
        let now: Timestamp = now.parse().expect("a time");
        assert_eq!(
            RunDir::default_path(&name, now),
            Path::new("/var/lib/skein-sim/runs/chain-k").join(dir)
        );
    }
}

#[test]
fn an_ending_is_recorded_as_elapsed_stopped_or_the_failures_kind() {
    for (ending, text) in [
        (RunEnding::Elapsed, "elapsed"),
        (RunEnding::Stopped, "stopped"),
        (RunEnding::Failed("medium-stopped"), "medium-stopped"),
    ] {
        let tmp = tempfile::tempdir().expect("a directory");
        let (file, run) = scenario(tmp.path());
        let dir = RunDir::create(tmp.path().join("run"), &file, &run).expect("made");
        dir.record_end(ending).expect("recorded");
        assert_eq!(record(&dir).ending.as_deref(), Some(text), "{ending:?}");
    }
}
