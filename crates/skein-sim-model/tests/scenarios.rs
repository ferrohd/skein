// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The example scenarios in `tests/scenarios/` (S2.05a and S2.05b acceptance), loaded from their
//! files, with the node checks and the links of their runs; and scenario files with problems.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::config::{BandVerdict, DownReason};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::identity::NodeId;
use skein_common::regulatory::{Band, Mounting};
use skein_common::units::Dbm;
use skein_sim_model::examples;
use skein_sim_model::link::{LinkTable, Outcome};
use skein_sim_model::scenario::{ImageConfig, LoadError, NodeCount, Scenario};

/// The node image's configuration the node checks run with: `skein-common`'s fixtures, written by
/// Nix (`checks.rust-fixtures`, ADR-077).
fn image() -> ImageConfig {
    ImageConfig::new(DEFAULTS_TOML.to_owned(), PROFILES_JSON.to_owned())
}

fn example(name: &str) -> PathBuf {
    examples::dir().join(format!("{name}.toml"))
}

fn count(n: u8) -> NodeCount {
    NodeCount::try_from(i64::from(n)).expect("test node count")
}

const fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("test node ID")
}

/// A scenario file in a fresh directory of the target's temporary directory.
fn scenario_file(test_name: &str, text: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test_name);
    fs::create_dir_all(&dir).expect("test directory");
    let path = dir.join("scenario.toml");
    fs::write(&path, text).expect("test scenario");
    path
}

#[test]
fn every_example_scenario_loads_runs_at_its_sizes_and_passes_the_node_checks() {
    let mut examples: Vec<PathBuf> = fs::read_dir(examples::dir())
        .expect("tests/scenarios")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "toml"))
        .collect();
    examples.sort();
    assert_eq!(examples.len(), 4, "{examples:?}");
    let image = image();
    for path in examples {
        let scenario = Scenario::load(&path).unwrap_or_else(|e| panic!("{e}"));
        let sizes: Vec<Option<NodeCount>> = if scenario.is_scalable() {
            vec![None, Some(count(5)), Some(count(20)), Some(count(50))]
        } else {
            vec![None]
        };
        for size in sizes {
            let run = size.map_or_else(
                || scenario.default_run(),
                |size| {
                    scenario
                        .run_of(size)
                        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
                },
            );
            let expected = size.unwrap_or_else(|| scenario.default_size());
            assert_eq!(
                run.nodes().len(),
                usize::from(expected.get()),
                "{}",
                path.display()
            );
            for (node, _, assessment) in run.assess(&image) {
                let config = assessment.config();
                assert!(config.is_ok(), "{} node {node}: {config:?}", path.display());
            }
        }
    }
}

#[test]
fn each_node_runs_the_bands_its_settings_allow() {
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .default_run();
    let assessments: Vec<_> = run.assess(&image()).collect();
    assert_eq!(assessments.len(), 20);
    for (node, _, assessment) in assessments {
        let config = assessment.config().expect("readable");
        assert_eq!(config.node_id(), Some(node));
        assert!(
            matches!(assessment.mesh24(), BandVerdict::Run(_)),
            "node {node}"
        );
        let mesh5 = assessment.mesh5();
        if node == id(200) {
            // The drone relay: uas forbids mesh5 (05, A4).
            assert_eq!(config.mounting(), Some(Mounting::Uas));
            assert!(
                matches!(
                    mesh5,
                    BandVerdict::Down(DownReason::MountingForbids(Mounting::Uas))
                ),
                "{mesh5:?}"
            );
        } else {
            assert_eq!(config.mounting(), Some(Mounting::Ground), "node {node}");
            assert!(
                matches!(mesh5, BandVerdict::Run(_)),
                "node {node}: {mesh5:?}"
            );
        }
    }
}

#[test]
fn a_loaded_scenario_keeps_its_file_and_its_route_files_as_read() {
    let path = example("gateway-failover");
    let scenario = Scenario::load(&path).expect("valid");
    assert_eq!(
        scenario.source(),
        fs::read_to_string(&path).expect("the scenario")
    );
    let routes: Vec<(PathBuf, String)> = scenario
        .routes()
        .map(|(file, text)| (file.as_path().to_owned(), text.to_owned()))
        .collect();
    let convoy = Path::new("routes/convoy.geojson");
    assert_eq!(
        routes,
        [(
            convoy.to_owned(),
            fs::read_to_string(examples::dir().join(convoy)).expect("the route")
        )]
    );
}

#[test]
fn a_missing_route_file_is_reported_at_its_trajectory() {
    let path = scenario_file(
        "missing-route",
        "name = \"x\"\nduration_s = 1\nseed = 0\n\
         geo_origin = { lat_deg = 0.0, lon_deg = 0.0 }\n\
         [[nodes]]\nid = 1\n\
         trajectory = { kind = \"route\", file = \"routes/nowhere.geojson\", speed_kmh = 5, height_m = 1 }\n",
    );
    let error = Scenario::load(&path).expect_err("no route file");
    assert_eq!(error.kind(), "scenario-invalid");
    let shown = error.to_string();
    assert!(
        shown.starts_with(&format!("{}:7:14: route file ", path.display())),
        "{shown}"
    );
    assert!(
        shown.ends_with("routes/nowhere.geojson: No such file or directory (os error 2)"),
        "{shown}"
    );
}

#[test]
fn every_problem_of_a_file_is_shown_on_its_own_line_at_its_place() {
    let path = scenario_file(
        "problems",
        "name = \"x\"\nduration_s = 1\nseed = 0\nnode_count = 2\n\
         [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.0 }\n\
         [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [1.0, 0.0], height_m = 1.0 }\n\
         [[events]]\nat_s = 0.9\nkind = \"node_up\"\nnode = 1\n\
         [[events]]\nat_s = 0.5\nkind = \"node_up\"\nnode = 1\n",
    );
    let error = Scenario::load(&path).expect_err("invalid");
    let LoadError::Invalid(invalid) = &error else {
        panic!("read error: {error}");
    };
    assert_eq!(invalid.path(), path);
    let file = path.display();
    assert_eq!(
        error.to_string(),
        // In the file's order, not in the order of the checks or of the timeline.
        format!(
            "{file}:4:14: node_count needs [[groups]]: without them a run has exactly the [[nodes]]\n\
             {file}:9:6: node ID 1 is used twice\n\
             {file}:11:1: node_up: node 1 is running\n\
             {file}:15:1: node_up: node 1 is running"
        )
    );
}

#[test]
fn the_link_table_tells_other_channels_and_unknown_card_limits() {
    // Node 1 is in the mesh "alpha" (mesh5 on 100+104); node 4 in `node4_mesh`.
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("link-table");
    fs::create_dir_all(&dir).expect("test directory");
    let run = |node4_mesh: &str| {
        let path = dir.join(format!("scenario-{node4_mesh}.toml"));
        fs::write(
            &path,
            format!(
                "name = \"link-table\"\nduration_s = 60\nseed = 7\n\
                 [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\n\
                 mesh.name = \"alpha\"\n\
                 [[nodes]]\nid = 1\n\
                 trajectory = {{ kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }}\n\
                 [[nodes]]\nid = 4\n\
                 trajectory = {{ kind = \"static\", pos = [50.0, 0.0], height_m = 1.5 }}\n\
                 [nodes.settings]\nmesh.name = \"{node4_mesh}\"\n"
            ),
        )
        .expect("scenario");
        Scenario::load(&path).expect("valid").default_run()
    };
    let outcomes = |table: &LinkTable| -> Vec<(Band, u8, u8, &'static str)> {
        table
            .rows
            .iter()
            .map(|row| {
                let outcome = match row.outcome {
                    Outcome::Budget(_) => "budget",
                    Outcome::Cut => "cut",
                    Outcome::TxPowerAtRunTime => "at run time",
                    Outcome::OtherChannel => "other channel",
                    Outcome::NotFinite => "not finite",
                };
                (row.band, row.from.get(), row.to.get(), outcome)
            })
            .collect()
    };

    // "a" starts mesh5 on 132+136: no mesh5 link between the two.
    let table = LinkTable::at(&run("a"), &image(), Duration::ZERO);
    assert_eq!(
        outcomes(&table),
        [
            (Band::Mesh24, 1, 4, "budget"),
            (Band::Mesh24, 4, 1, "budget"),
            (Band::Mesh5, 1, 4, "other channel"),
            (Band::Mesh5, 4, 1, "other channel"),
        ]
    );

    // A profile without an EIRP term on mesh5 (as the ham profiles): only the card limits mesh5,
    // and the card is known at run time.
    let profiles = PROFILES_JSON.replacen("\"maxEirpDbm\": 27", "\"maxEirpDbm\": null", 1);
    let unlimited = ImageConfig::new(DEFAULTS_TOML.to_owned(), profiles);
    let table = LinkTable::at(&run("alpha"), &unlimited, Duration::ZERO);
    assert_eq!(
        outcomes(&table),
        [
            (Band::Mesh24, 1, 4, "budget"),
            (Band::Mesh24, 4, 1, "budget"),
            (Band::Mesh5, 1, 4, "at run time"),
            (Band::Mesh5, 4, 1, "at run time"),
        ]
    );
}

#[test]
fn a_node_that_cannot_read_its_configuration_is_listed_and_has_no_links() {
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .default_run();
    let broken = ImageConfig::new(DEFAULTS_TOML.to_owned(), "{}".to_owned());
    let table = LinkTable::at(&run, &broken, Duration::ZERO);
    assert_eq!(table.rows, []);
    assert_eq!(
        table.unreadable,
        run.nodes().keys().copied().collect::<Vec<_>>()
    );
    assert_eq!(LinkTable::at(&run, &image(), Duration::ZERO).unreadable, []);
}

#[test]
fn the_mixed_relay_reaches_its_tripod_over_the_peering_threshold() {
    // mesh24's mesh_rssi_threshold (04 §4.1): the relay 717 m away and 120 m up peers with the
    // tripod only through mixed's free-space exponent (ADR-102).
    const MESH24_RSSI_THRESHOLD: Dbm = Dbm::from_whole(-80);
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .default_run();
    let table = LinkTable::at(&run, &image(), Duration::ZERO);
    for (from, to) in [(id(1), id(200)), (id(200), id(1))] {
        let row = table
            .rows
            .iter()
            .find(|row| row.band == Band::Mesh24 && row.from == from && row.to == to)
            .expect("a mesh24 link");
        let Outcome::Budget(budget) = row.outcome else {
            panic!("{from} -> {to}: {:?}", row.outcome);
        };
        // The node compares the RSSI its radio reports, in whole dBm.
        assert!(
            budget.rssi() >= MESH24_RSSI_THRESHOLD,
            "{from} -> {to}: {}",
            budget.rssi()
        );
    }
}
