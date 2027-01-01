// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a run's directory.

use std::fmt::Write as _;

use rstest::rstest;
use skein_common::testing::{ms, node_id};
use skein_sim_model::examples;
use skein_sim_model::scenario::Scenario;
use skein_sim_model::testing::node_count;
use strum::VariantArray as _;

use super::*;

const SCENARIO: &str = "name = \"two-nodes\"\nduration_s = 90\nseed = 7\n\
    [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
    [[nodes]]\nid = 4\ntrajectory = { kind = \"static\", pos = [100.0, 0.0], height_m = 1.5 }\n";

/// A route east from `geo_origin`, with CRLFs and no final newline, which a copy must keep.
const EAST: &str =
    "{\"type\": \"LineString\",\r\n  \"coordinates\": [[12.4964, 41.9028], [12.5, 41.9028]]}";

/// A scenario file in `dir`, loaded, and its run.
fn scenario(dir: &Path) -> (Scenario, Run) {
    let file = dir.join("two-nodes.toml");
    fs::write(&file, SCENARIO).expect("the scenario");
    let scenario = Scenario::load(&file).expect("valid");
    let run = scenario.default_run().clone();
    (scenario, run)
}

/// The text of a scenario in which node n drives the route file `files[n - 1]`.
fn route_scenario_text(files: &[&str]) -> String {
    let mut text = "name = \"routes\"\nduration_s = 60\nseed = 1\n\
                    geo_origin = { lat_deg = 41.9028, lon_deg = 12.4964 }\n"
        .to_owned();
    for (n, file) in (1_u8..).zip(files) {
        write!(
            text,
            "[[nodes]]\nid = {n}\n\
             trajectory = {{ kind = \"route\", file = \"{file}\", speed_kmh = 60, height_m = 1.5 }}\n"
        )
        .expect("written");
    }
    text
}

/// Writes `text` at `path`, with its parents.
fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("its parents");
    fs::write(path, text).expect("written");
}

/// Every file under `dir`, by its path within it, in order.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).expect("a directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path.strip_prefix(dir).expect("within").to_owned());
            }
        }
    }
    found.sort();
    found
}

fn record(dir: &RunDir) -> RunRecord {
    toml::from_str(&fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml"))
        .expect("a record")
}

#[test]
fn a_run_directory_holds_the_scenario_its_record_and_an_empty_flows_directory() {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("runs/two-nodes/1"), &scenario, &run).expect("made");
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
            provenance: None,
            start: None,
            setup: None,
            ending: None,
            stopped_s: None,
        }
    );
}

/// A setup of 41.2345 s, nodes 2, 9 and 10 booted in 2.3456, 2.41 and 30.5 s.
fn setup() -> Setup {
    Setup {
        took: Duration::from_micros(41_234_500),
        boots: [(10, 30_500_000), (2, 2_345_600), (9, 2_410_000)]
            .into_iter()
            .map(|(node, boot)| (node_id(node), Duration::from_micros(boot)))
            .collect(),
    }
}

/// [`setup`] as `run.toml` holds it: whole milliseconds, those below each time, the nodes in order.
const SETUP_TOML: &str =
    "\n[setup]\ntook_ms = 41234\n\n[setup.boot_ms]\n2 = 2345\n9 = 2410\n10 = 30500\n";

#[test]
fn the_scenario_as_run_is_the_text_loaded_even_if_its_file_changed_since() {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    fs::write(
        tmp.path().join("two-nodes.toml"),
        SCENARIO.replace("seed = 7", "seed = 8"),
    )
    .expect("edited after loading");
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    assert_eq!(
        fs::read(dir.path().join(SCENARIO_TOML)).expect("the scenario as run"),
        SCENARIO.as_bytes()
    );
}

#[test]
fn a_route_scenarios_directory_holds_its_routes_as_read_where_the_scenario_names_them() {
    let tmp = tempfile::tempdir().expect("a directory");
    let convoy = fs::read_to_string(examples::dir().join("routes/convoy.geojson"))
        .expect("the example route");
    let source = tmp.path().join("scenarios");
    // Nodes 1 and 2 name one file in two ways.
    let text = route_scenario_text(&[
        "routes/convoy.geojson",
        "./routes//convoy.geojson",
        "east.geojson",
    ]);
    put(&source.join("convoy.toml"), &text);
    put(&source.join("routes/convoy.geojson"), &convoy);
    put(&source.join("east.geojson"), EAST);
    let scenario = Scenario::load(&source.join("convoy.toml")).expect("valid");
    for file in ["convoy.toml", "routes/convoy.geojson", "east.geojson"] {
        fs::write(source.join(file), "edited after loading").expect("edited");
    }

    let dir =
        RunDir::create(tmp.path().join("run"), &scenario, scenario.default_run()).expect("made");
    assert_eq!(
        files(dir.path()),
        [
            "east.geojson",
            "routes/convoy.geojson",
            "run.toml",
            "scenario.toml"
        ]
        .map(PathBuf::from)
    );
    for (file, expected) in [
        (SCENARIO_TOML, text.as_str()),
        ("routes/convoy.geojson", &convoy),
        ("east.geojson", EAST),
    ] {
        assert_eq!(
            fs::read(dir.path().join(file)).expect("a copy"),
            expected.as_bytes(),
            "{file}"
        );
    }
    // The directory is the scenario, whole: it runs again from there.
    let again = Scenario::load(&dir.path().join(SCENARIO_TOML)).expect("valid");
    assert!(
        again.routes().eq(scenario.routes()),
        "the same route files, as read"
    );
}

#[rstest]
#[case::the_scenario_as_run("scenario.toml", Some(SCENARIO_TOML))]
#[case::the_runs_record("run.toml", Some(RUN_TOML))]
#[case::the_record_while_it_is_written("run.toml.new", Some(RUN_TOML_ASIDE))]
#[case::in_the_flows_directory("flows/convoy.geojson", Some(FLOWS))]
#[case::in_the_metrics_directory("metrics/convoy.geojson", Some(METRICS))]
#[case::the_events_as_played("events.csv", Some(EVENTS))]
#[case::in_the_report_directory("report/convoy.geojson", Some(REPORT))]
#[case::the_events_files_name_and_more("events.csv.geojson", None)]
#[case::the_report_directorys_name_and_more("reports.geojson", None)]
#[case::the_flows_directorys_name_and_more("flows.geojson", None)]
#[case::flows_within_another_directory("routes/flows/convoy.geojson", None)]
fn a_route_file_at_one_of_the_directorys_own_names_is_refused_before_anything_is_made(
    #[case] file: &str,
    #[case] own: Option<&str>,
) {
    let tmp = tempfile::tempdir().expect("a directory");
    let source = tmp.path().join("scenarios");
    put(&source.join("s.toml"), &route_scenario_text(&[file]));
    put(&source.join(file), EAST);
    let scenario = Scenario::load(&source.join("s.toml")).expect("valid");
    let path = tmp.path().join("run");
    let made = RunDir::create(path.clone(), &scenario, scenario.default_run());
    if let Some(own) = own {
        assert!(
            matches!(&made, Err(e @ OutputError::RouteAtOwnName { file: f, own: o })
                if f.as_path() == Path::new(file) && *o == own
                    && e.kind() == "output-route-at-own-name"),
            "{made:?}"
        );
        assert!(!path.exists(), "nothing made");
    } else {
        let dir = made.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            fs::read_to_string(dir.path().join(file)).expect("the copy"),
            EAST
        );
    }
}

#[test]
fn the_start_and_the_ending_are_added_to_the_record_and_nothing_is_left_aside() {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    let start: Timestamp = "2026-12-22T18:30:05.25Z".parse().expect("a time");
    dir.record_start(start, &setup()).expect("recorded");
    dir.record_end(Ok(RunEnding::Elapsed)).expect("recorded");
    let written = record(&dir);
    assert_eq!(
        (written.start, written.ending.as_deref()),
        (Some(start), Some("elapsed"))
    );
    assert_eq!(
        written.setup,
        Some(SetupRecord::of(&setup())),
        "the setup kept as the ending was added"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml"),
        format!(
            "scenario = \"two-nodes\"\nseed = 7\nnodes = 2\nduration_s = 90.0\n\
             skein_sim = \"{}\"\nstart = \"2026-12-22T18:30:05.25Z\"\nending = \"elapsed\"\n\
             {SETUP_TOML}",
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
    let (scenario, run) = scenario(tmp.path());
    let taken = tmp.path().join("taken");
    fs::create_dir(&taken).expect("made");
    fs::write(taken.join("notes.txt"), "mine").expect("written");
    let refused = RunDir::create(taken.clone(), &scenario, &run);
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
    assert!(RunDir::create(empty, &scenario, &run).is_ok());
}

#[rstest]
#[case::an_offset_and_part_of_a_millisecond(
    "2026-12-22T18:30:05.9996+01:00",
    "20261222T173005.999Z"
)]
#[case::utc_on_the_second("2026-12-22T17:30:05Z", "20261222T173005.000Z")]
fn a_run_goes_by_default_under_its_scenario_at_its_utc_start_to_the_millisecond(
    #[case] now: &str,
    #[case] dir: &str,
) {
    let name = ScenarioName::try_from("chain-k".to_owned()).expect("a name");
    let now: Timestamp = now.parse().expect("a time");
    assert_eq!(
        RunDir::default_path(&name, now),
        Path::new("/var/lib/skein-sim/runs/chain-k").join(dir)
    );
}

#[rstest]
#[case::elapsed(Ok(RunEnding::Elapsed), "elapsed", None)]
#[case::stopped_with_its_time(Ok(RunEnding::Stopped { after: ms(41_500) }), "stopped", Some(41.5))]
#[case::failed_with_its_kind(Err("medium-stopped"), "medium-stopped", None)]
fn an_ending_is_recorded_as_elapsed_stopped_with_its_time_or_the_failures_kind_and_read_back(
    #[case] ending: Result<RunEnding, &str>,
    #[case] text: &str,
    #[case] stopped_s: Option<f64>,
) {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    assert_eq!(
        dir.recorded().expect("read"),
        Recorded {
            nodes: node_count(2),
            skein_sim: env!("CARGO_PKG_VERSION").to_owned(),
            provenance: None,
            start: None,
            ending: None
        },
        "not ended yet"
    );
    dir.record_end(ending).expect("recorded");
    let written = record(&dir);
    assert_eq!(
        (written.ending.as_deref(), written.stopped_s),
        (Some(text), stopped_s)
    );
    let opened = RunDir::open(dir.path().to_owned()).expect("opened");
    assert_eq!(
        opened.recorded().expect("read"),
        Recorded {
            nodes: node_count(2),
            skein_sim: env!("CARGO_PKG_VERSION").to_owned(),
            provenance: None,
            start: None,
            ending: Some(ending.map_err(str::to_owned))
        }
    );
}

/// The duration of a run, which its measurements last if it elapses.
const DURATION: Duration = ms(90_000);

#[rstest]
#[case::elapsed(RunEnding::Elapsed, "the scenario's duration elapsed", DURATION)]
#[case::stopped(
    RunEnding::Stopped { after: ms(41_500) },
    "stopped at 41.5 s: no samples after it",
    ms(41_500)
)]
fn an_ending_says_what_bounds_the_samples_which_end_with_the_run_or_at_its_stop(
    #[case] ending: RunEnding,
    #[case] text: &str,
    #[case] end: Duration,
) {
    assert_eq!(
        (ending.to_string().as_str(), ending.end(DURATION)),
        (text, end)
    );
}

#[rstest]
#[case::stopped_without_its_time("ending = \"stopped\"\n")]
#[case::a_time_without_an_ending("stopped_s = 3.0\n")]
#[case::elapsed_with_a_time("ending = \"elapsed\"\nstopped_s = 3.0\n")]
#[case::a_failure_with_a_time("ending = \"medium-stopped\"\nstopped_s = 3.0\n")]
#[case::a_negative_time("ending = \"stopped\"\nstopped_s = -3.0\n")]
fn a_record_of_an_ending_no_run_has_is_refused(#[case] ending: &str) {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    let original = fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml");
    fs::write(dir.path().join(RUN_TOML), format!("{original}{ending}")).expect("written");
    let refused = dir.recorded();
    assert!(
        matches!(&refused, Err(e @ OutputError::Ending(_)) if e.kind() == "output-record-invalid"),
        "{refused:?}"
    );
}

#[rstest]
#[case::no_node("0")]
#[case::beyond_the_node_ids("255")]
#[case::not_a_number("one")]
fn a_record_of_a_boot_of_no_node_is_refused(#[case] node: &str) {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    let original = fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml");
    let setup = format!("\n[setup]\ntook_ms = 1\n\n[setup.boot_ms]\n{node} = 1\n");
    fs::write(dir.path().join(RUN_TOML), format!("{original}{setup}")).expect("written");
    let refused = dir.recorded();
    assert!(
        matches!(&refused, Err(OutputError::Record { .. })),
        "{refused:?}"
    );
}

#[rstest]
#[case::no_node(0)]
#[case::more_than_there_are_node_ids(255)]
fn a_record_of_a_size_no_run_has_is_refused_as_it_is_read(#[case] nodes: u8) {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    let original = fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml");
    let edited = original.replace("nodes = 2\n", &format!("nodes = {nodes}\n"));
    assert_ne!(edited, original, "the size is in the record");
    fs::write(dir.path().join(RUN_TOML), edited).expect("written");
    let refused = dir.recorded();
    assert!(
        matches!(
            &refused,
            Err(e @ OutputError::Nodes { source: NodeCountError::OutOfRange(got), .. })
                if *got == nodes.to_string() && e.kind() == "output-record-invalid"
        ),
        "{refused:?}"
    );
}

/// A provenance with its revision and `fast_repair` unknown.
fn provenance() -> Provenance {
    Provenance::from_fn(|name| match name {
        FactName::Revision => Fact::Unknown("no revision".to_owned()),
        FactName::Nixos => Fact::Known("26.11.20261203.dd3cfca".to_owned()),
        FactName::Kernel => Fact::Known("6.18.66".to_owned()),
        FactName::BatmanAdv => Fact::Known("2025.4".to_owned()),
        FactName::FastRepair => Fact::Unknown("no parameter".to_owned()),
    })
}

#[test]
fn the_provenance_is_recorded_as_each_fact_known_or_why_not_and_read_back() {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    dir.record_provenance(&provenance()).expect("recorded");
    let start: Timestamp = "2026-12-22T18:30:05.25Z".parse().expect("a time");
    dir.record_start(start, &setup()).expect("recorded");
    assert_eq!(
        fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml"),
        format!(
            "scenario = \"two-nodes\"\nseed = 7\nnodes = 2\nduration_s = 90.0\n\
             skein_sim = \"{}\"\nstart = \"2026-12-22T18:30:05.25Z\"\n\n\
             [provenance.known]\nbatman_adv = \"2025.4\"\nkernel = \"6.18.66\"\n\
             nixos = \"26.11.20261203.dd3cfca\"\n\n\
             [provenance.unknown]\nfast_repair = \"no parameter\"\nrevision = \"no revision\"\n\
             {SETUP_TOML}",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert_eq!(
        dir.recorded().expect("read"),
        Recorded {
            nodes: node_count(2),
            skein_sim: env!("CARGO_PKG_VERSION").to_owned(),
            provenance: Some(provenance()),
            start: Some(start),
            ending: None,
        }
    );
}

#[test]
fn each_fact_of_a_provenance_is_recorded_under_its_name_and_read_back_to_its_place() {
    // Each fact unknown in turn, then none.
    let names = FactName::VARIANTS;
    for unknown in names.iter().copied().map(Some).chain([None]) {
        let provenance = Provenance::from_fn(|name| {
            if Some(name) == unknown {
                Fact::Unknown(format!("no {name}"))
            } else {
                Fact::Known(format!("{name} 1"))
            }
        });
        let tmp = tempfile::tempdir().expect("a directory");
        let (scenario, run) = scenario(tmp.path());
        let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
        dir.record_provenance(&provenance).expect("recorded");
        let written = record(&dir).provenance.expect("a provenance");
        let known = names
            .iter()
            .filter(|&&name| Some(name) != unknown)
            .map(|name| (name.to_string(), format!("{name} 1")));
        let unknown_why = unknown.map(|name| (name.to_string(), format!("no {name}")));
        assert_eq!(
            (written.known, written.unknown),
            (known.collect(), unknown_why.into_iter().collect()),
            "{unknown:?}"
        );
        assert_eq!(
            dir.recorded().expect("read").provenance,
            Some(provenance),
            "{unknown:?}"
        );
    }
}

#[rstest]
// The unknown facts' table is the file's last: a line added at its end joins it.
#[case::a_fact_both_known_and_unknown(
    |original: &str| format!("{original}kernel = \"no kernel\"\n")
)]
#[case::a_fact_missing(|original: &str| original.replace("revision = \"no revision\"\n", ""))]
#[case::another_fact_too(|original: &str| format!("{original}uptime = \"1 h\"\n"))]
fn a_record_of_a_provenance_without_each_fact_once_is_refused(#[case] edit: fn(&str) -> String) {
    let tmp = tempfile::tempdir().expect("a directory");
    let (scenario, run) = scenario(tmp.path());
    let dir = RunDir::create(tmp.path().join("run"), &scenario, &run).expect("made");
    dir.record_provenance(&provenance()).expect("recorded");
    let original = fs::read_to_string(dir.path().join(RUN_TOML)).expect("run.toml");
    let edited = edit(&original);
    assert_ne!(edited, original);
    fs::write(dir.path().join(RUN_TOML), edited).expect("written");
    let refused = dir.recorded();
    assert!(
        matches!(&refused, Err(e @ OutputError::Provenance(_)) if e.kind() == "output-record-invalid"),
        "{refused:?}"
    );
}

#[test]
fn a_record_that_names_no_columns_is_an_error_of_its_own_kind_that_says_so() {
    let refused = columns::columns::<u8>().expect_err("a number names no columns");
    let error = OutputError::from(refused);
    assert_eq!(error.kind(), "output-columns");
    assert_eq!(
        error.to_string(),
        "u8 is not a struct of named fields: it names no columns"
    );
}

#[test]
fn a_directory_without_a_runs_record_is_not_a_runs() {
    let tmp = tempfile::tempdir().expect("a directory");
    let opened = RunDir::open(tmp.path().to_owned());
    assert!(
        matches!(&opened, Err(e @ OutputError::Io { .. }) if e.kind() == "output-failed"),
        "{opened:?}"
    );
}
