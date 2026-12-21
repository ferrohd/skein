// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The example scenarios in `tests/scenarios/` (S2.05a and S2.05b acceptance), loaded from their
//! files, and the `skein-sim check` command on them.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use skein_common::config::{BandVerdict, DownReason, NodeId};
use skein_common::regulatory::{Band, Mounting};
use skein_common::units::Dbm;
use skein_sim::link::{LinkTable, Outcome};
use skein_sim::scenario::{ImageConfig, LoadError, NodeCount, Scenario};
use skein_sim::testbed::session::{self, Paths, RunError};
use skein_sim::testbed::{LinkState, Netns, NodeBed};

/// The node image's configuration the node checks run with: `skein-common`'s fixtures, written by
/// Nix (`checks.rust-fixtures`, ADR-077).
fn image() -> ImageConfig {
    ImageConfig::new(
        include_str!("../../skein-common/tests/fixtures/defaults.toml").to_owned(),
        include_str!("../../skein-common/tests/fixtures/profiles.json").to_owned(),
    )
}

fn scenarios_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scenarios")
}

fn example(name: &str) -> PathBuf {
    scenarios_dir().join(format!("{name}.toml"))
}

fn count(n: u8) -> NodeCount {
    NodeCount::try_from(i64::from(n)).expect("test node count")
}

const fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("test node ID")
}

/// A node system as simhost links it, in a fresh directory of the target's temporary directory: a
/// directory whose `etc/skein` holds `defaults_toml` and `skein-common`'s `profiles.json`, and
/// the link to it, which simhost's other paths go with.
fn node_system(test_name: &str, defaults_toml: &str) -> Paths {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test_name);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("an earlier run's directory");
    }
    let config = dir.join("nixos-system/etc/skein");
    fs::create_dir_all(&config).expect("test node system");
    fs::write(config.join("defaults.toml"), defaults_toml).expect("defaults.toml");
    fs::write(
        config.join("profiles.json"),
        include_str!("../../skein-common/tests/fixtures/profiles.json"),
    )
    .expect("profiles.json");
    let link = dir.join("node-system");
    std::os::unix::fs::symlink(dir.join("nixos-system"), &link).expect("link");
    Paths {
        node_system: link,
        ..Paths::simhost()
    }
}

const DEFAULTS_TOML: &str = include_str!("../../skein-common/tests/fixtures/defaults.toml");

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
    let mut examples: Vec<PathBuf> = fs::read_dir(scenarios_dir())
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
fn a_prepared_run_gives_each_node_two_radios_an_eud_link_where_it_has_an_eud_and_a_container() {
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .default_run();
    let paths = node_system("prepared-run", DEFAULTS_TOML);
    let plan = session::prepare(&run, &paths).expect("prepared");
    let ids: Vec<NodeId> = plan.nodes().iter().map(NodeBed::id).collect();
    assert_eq!(ids, run.nodes().keys().copied().collect::<Vec<_>>());
    // Every container boots the linked system with its own node.toml and the run's passphrase.
    let system = paths.node_system.canonicalize().expect("linked");
    let passphrase = plan
        .containers()
        .next()
        .expect("nodes")
        .passphrase()
        .expose_secret();
    assert!(
        passphrase.len() == 32 && passphrase.bytes().all(|b| b.is_ascii_alphanumeric()),
        "32 letters and digits"
    );
    for container in plan.containers() {
        assert_eq!(container.system().path(), system);
        assert_eq!(
            container.node_toml(),
            run.nodes()[&container.node()].node_toml()
        );
        assert_eq!(container.passphrase().expose_secret(), passphrase);
    }
    // mixed.toml: node 1's EUD is plugged in, node 200 and the first grid have none, the second
    // grid's 9 are unplugged.
    let (mut attached, mut detached, mut none) = (Vec::new(), 0, 0);
    for node in plan.nodes() {
        assert_eq!(node.radios().len(), 2);
        match node.eud_link().map(|link| link.eud_end().state()) {
            Some(LinkState::Up) => attached.push(node.id()),
            Some(LinkState::Down) => detached += 1,
            None => none += 1,
        }
        let namespaces: Vec<Netns> = node.namespaces().collect();
        assert_eq!(namespaces.len(), 1 + usize::from(node.eud_link().is_some()));
    }
    assert_eq!((attached, detached, none), (vec![id(1)], 9, 10));
}

#[test]
fn a_run_with_a_nodes_power_events_is_refused_before_it_touches_simhost() {
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .default_run();
    let prepared = node_system("power-events", DEFAULTS_TOML);
    let paths = Paths {
        lock: prepared.node_system.with_file_name("run.lock"),
        ..prepared
    };
    let plan = session::prepare(&run, &paths).expect("prepared");
    let refused = futures::executor::block_on(session::run(
        &plan,
        &paths,
        Duration::from_secs(1),
        std::future::pending(),
    ));
    let Err(error @ RunError::NotYet(_)) = refused else {
        panic!("not refused: {refused:?}");
    };
    assert_eq!(error.kind(), "event-not-yet");
    assert_eq!(
        error.to_string(),
        "40 s: crash on node 200: the testbed runs a node's power events from S2.09b"
    );
    assert!(!paths.lock.exists(), "the run lock was never taken");
}

#[test]
fn a_run_needs_a_node_system_whose_configuration_every_node_can_read() {
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .default_run();
    let paths = Paths {
        node_system: Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-node-system"),
        ..Paths::simhost()
    };
    let missing = session::prepare(&run, &paths).expect_err("no node system");
    assert_eq!(missing.kind(), "node-system-missing");

    let paths = node_system("unreadable-defaults", "[node]\nno_such_key = 1\n");
    let unreadable = session::prepare(&run, &paths).expect_err("unreadable defaults");
    assert!(
        matches!(unreadable, RunError::NodeConfig { node, .. } if node == id(1)),
        "the first node: {unreadable:?}"
    );
    assert_eq!(unreadable.kind(), "defaults-toml-invalid");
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
fn check_ends_quietly_when_its_reader_stops_early() {
    // `skein-sim check … | head`: 50 nodes of mixed and every link on both bands, about 300 kB,
    // far more than a pipe holds (64 KiB), so the reader is gone while check still writes.
    let mixed = example("mixed");
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skein-common/tests/fixtures");
    let mut child = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
        .arg("check")
        .arg(&mixed)
        .args(["--nodes", "50", "--links", "--node-config"])
        .arg(&config)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("skein-sim runs");
    let mut stdout = child.stdout.take().expect("piped");
    let mut head = [0_u8; 64];
    stdout.read_exact(&mut head).expect("the report starts");
    drop(stdout);
    let out = child.wait_with_output().expect("skein-sim ends");
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).as_ref()
        ),
        (Some(0), "")
    );
    assert!(head.starts_with(b"mixed: 50 nodes"), "{head:?}");
}

#[test]
fn check_prints_the_run_or_the_problems_and_exits_accordingly() {
    let check = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
            .arg("check")
            .args(args)
            .output()
            .expect("skein-sim runs");
        (
            out.status.code(),
            String::from_utf8(out.stdout).expect("UTF-8"),
            String::from_utf8(out.stderr).expect("UTF-8"),
        )
    };
    let chain = example("chain");
    let chain = chain.to_str().expect("UTF-8 path");

    let (code, out, err) = check(&[chain, "--nodes", "3"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.first(), Some(&"chain: 3 nodes, 300 s, seed 7"));
    assert_eq!(lines.len(), 4, "{out}");
    assert!(
        lines[3].contains("group 1 #2") && lines[3].contains("(300, 0)"),
        "{out}"
    );

    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skein-common/tests/fixtures");
    let (code, out, _) = check(&[chain, "--node-config", config.to_str().expect("UTF-8")]);
    assert_eq!(code, Some(0));
    assert!(
        out.lines()
            .skip(1)
            .all(|l| l.contains("mesh24 run") && l.contains("mesh5 run")),
        "{out}"
    );

    let failover = example("gateway-failover");
    let failover = failover.to_str().expect("UTF-8 path");
    let (code, out, err) = check(&[failover]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines.get(4..),
        Some(
            &[
                "events:",
                "  200 s: uplink_down on node 1",
                "  300 s: radar on node 1",
                "  400 s: link_cut 4–7 on mesh5",
                "  450 s: jam_band on node 7, mesh24, at -75 dBm, for 30 s",
                "traffic:",
                "  internet from node 7",
                "  ptt on TG1: talkers 1, 7, 5 s every 30 s",
                "  video_source on node 4",
                "  video_subscribe: node 7 watches node 4",
            ][..]
        ),
        "{out}"
    );

    let (code, _, err) = check(&[failover, "--nodes", "5"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("has no [[groups]]"), "{err}");

    let bad = scenario_file("check-bad", "name = \"x\"\nduration_s = 0\nseed = 0\n");
    let (code, _, err) = check(&[bad.to_str().expect("UTF-8")]);
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with(&format!("{}:2:14:", bad.display())),
        "{err}"
    );
}

#[test]
fn check_prints_every_link_with_the_references_budget() {
    // Nodes 1 and 4, 150 m apart, in the run of seed 7 and the mesh "alpha": the inputs of the
    // 150-m cases of tools/link-budget-reference, which give 7 dB on mesh24 and −2 dB on mesh5
    // (5500 MHz, the first pair of "alpha").
    let path = scenario_file(
        "links",
        "name = \"links\"\nduration_s = 60\nseed = 7\n\
         [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"alpha\"\n\
         [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
         [[nodes]]\nid = 4\ntrajectory = { kind = \"static\", pos = [150.0, 0.0], height_m = 1.5 }\n",
    );
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skein-common/tests/fixtures");
    let out = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
        .args([
            "check",
            path.to_str().expect("UTF-8"),
            "--links",
            "--node-config",
        ])
        .arg(&config)
        .output()
        .expect("skein-sim runs");
    assert_eq!(out.status.code(), Some(0));
    let out = String::from_utf8(out.stdout).expect("UTF-8");
    let links: Vec<(String, String)> = out
        .lines()
        .skip_while(|line| !line.starts_with("links at t = 0"))
        .skip(1)
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            (
                format!("{} {}->{}", fields[0], fields[1], fields[3]),
                format!("{} {}", fields[fields.len() - 2], fields[fields.len() - 1]),
            )
        })
        .collect();
    let expect = |link: &str, snr: &str| (link.to_owned(), snr.to_owned());
    assert_eq!(
        links,
        [
            expect("mesh24 1->4", "7 dB"),
            expect("mesh24 4->1", "7 dB"),
            expect("mesh5 1->4", "-2 dB"),
            expect("mesh5 4->1", "-2 dB"),
        ],
        "{out}"
    );

    // Without the node image's configuration there is no TX power to compute.
    let refused = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
        .args(["check", path.to_str().expect("UTF-8"), "--links"])
        .output()
        .expect("skein-sim runs");
    assert_eq!(refused.status.code(), Some(2), "a usage error");
}

#[test]
fn check_shows_what_the_events_in_force_do_to_each_link() {
    // The reference's 150-m link (seed 7, mesh "alpha"): −84.45 dBm and 6.55 dB on mesh24.
    let path = scenario_file(
        "link-events",
        "name = \"link-events\"\nduration_s = 60\nseed = 7\n\
         [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"alpha\"\n\
         [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
         [[nodes]]\nid = 4\ntrajectory = { kind = \"static\", pos = [150.0, 0.0], height_m = 1.5 }\n\
         [[events]]\nat_s = 10\nkind = \"link_degrade\"\nnodes = [1, 4]\nband = \"mesh24\"\n\
         attenuation_db = 3\n\
         [[events]]\nat_s = 20\nkind = \"jam_band\"\nnode = 4\nband = \"mesh24\"\n\
         interference_dbm = -91\nduration_s = 10\n\
         [[events]]\nat_s = 20\nkind = \"link_cut\"\nnodes = [4, 1]\nband = \"mesh5\"\n",
    );
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skein-common/tests/fixtures");
    let links_at = |at: &str| -> Vec<String> {
        let out = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
            .arg("check")
            .arg(&path)
            .args(["--links", "--at", at, "--node-config"])
            .arg(&config)
            .output()
            .expect("skein-sim runs");
        assert_eq!(out.status.code(), Some(0));
        String::from_utf8(out.stdout)
            .expect("UTF-8")
            .lines()
            .skip_while(|line| !line.starts_with("links at t ="))
            .skip(1)
            .take_while(|line| line.starts_with("  "))
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    };
    assert_eq!(
        links_at("0"),
        [
            "mesh24 1 -> 4 -84.45 dBm 7 dB",
            "mesh24 4 -> 1 -84.45 dBm 7 dB",
            "mesh5 1 -> 4 -92.5 dBm -2 dB",
            "mesh5 4 -> 1 -92.5 dBm -2 dB",
        ]
    );
    // 3 dB more loss both ways: 3.55 dB.
    assert_eq!(
        links_at("10")[..2],
        [
            "mesh24 1 -> 4 -87.45 dBm 4 dB (degraded by 3 dB)",
            "mesh24 4 -> 1 -87.45 dBm 4 dB (degraded by 3 dB)",
        ]
    );
    // The jammer near node 4 doubles its noise (−91 ⊕ −91 = −87.99 dBm): 0.53 dB into node 4.
    assert_eq!(
        links_at("20"),
        [
            "mesh24 1 -> 4 -87.45 dBm 1 dB (degraded by 3 dB, jammed at -91 dBm)",
            "mesh24 4 -> 1 -87.45 dBm 4 dB (degraded by 3 dB)",
            "mesh5 1 -> 4 cut: -10 dB",
            "mesh5 4 -> 1 cut: -10 dB",
        ]
    );
    assert_eq!(
        links_at("30")[..2],
        [
            "mesh24 1 -> 4 -87.45 dBm 4 dB (degraded by 3 dB)",
            "mesh24 4 -> 1 -87.45 dBm 4 dB (degraded by 3 dB)",
        ]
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
    let profiles = include_str!("../../skein-common/tests/fixtures/profiles.json").replacen(
        "\"maxEirpDbm\": 27",
        "\"maxEirpDbm\": null",
        1,
    );
    let unlimited = ImageConfig::new(
        include_str!("../../skein-common/tests/fixtures/defaults.toml").to_owned(),
        profiles,
    );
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
    let broken = ImageConfig::new(
        include_str!("../../skein-common/tests/fixtures/defaults.toml").to_owned(),
        "{}".to_owned(),
    );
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

#[test]
fn check_places_a_route_node_where_its_track_is_at_the_time_asked() {
    // gateway-failover: node 4 leaves node 1's site (0, 0) at 60 km/h on routes/convoy.geojson and
    // stops 82.98 s later 1128 m east and 800 m north (GeographicLib), 505 m from node 7.
    let failover = example("gateway-failover");
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skein-common/tests/fixtures");
    let check = |extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
            .arg("check")
            .arg(&failover)
            .arg("--node-config")
            .arg(&config)
            .args(extra)
            .output()
            .expect("skein-sim runs");
        (
            out.status.code(),
            String::from_utf8(out.stdout).expect("UTF-8"),
            String::from_utf8(out.stderr).expect("UTF-8"),
        )
    };
    // One direction's SNR on mesh24, from the line "  mesh24    1 -> 4    -52.31 dBm   39 dB".
    let snr = |out: &str, from: u8, to: u8| -> i32 {
        let prefix = format!("mesh24  {from:>3} -> {to:<3}");
        let line = out
            .lines()
            .find(|l| l.trim_start().starts_with(prefix.trim_start()))
            .unwrap_or_else(|| panic!("no {prefix} in\n{out}"));
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields[fields.len() - 2].parse().expect("whole dB")
    };

    let (code, out, err) = check(&[]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let route = out
        .lines()
        .find(|l| l.contains("route "))
        .expect("node 4's line");
    assert!(
        route.ends_with(
            "routes/convoy.geojson: 1.38 km at 60 km/h from 0 s, ends at 83.0 s, at 1.5 m"
        ),
        "{route}"
    );

    let (code, start, _) = check(&["--links"]);
    assert_eq!(code, Some(0));
    assert!(start.contains("links at t = 0 s"), "{start}");
    let (code, end, _) = check(&["--links", "--at", "90"]);
    assert_eq!(code, Some(0));
    assert!(end.contains("links at t = 90 s"), "{end}");
    assert!(
        snr(&end, 1, 4) < snr(&start, 1, 4),
        "node 4 drove away from node 1"
    );
    assert!(snr(&end, 4, 7) > snr(&start, 4, 7), "and towards node 7");
    assert_eq!(
        snr(&end, 1, 7),
        snr(&start, 1, 7),
        "nodes 1 and 7 stand still"
    );

    let (code, _, err) = check(&["--links", "--at", "601"]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("--at 601 s is after the end of the run (600 s)"),
        "{err}"
    );
    let (code, _, _) = check(&["--at", "60"]);
    assert_eq!(code, Some(2), "--at without --links is a usage error");
}

#[test]
fn check_describes_walkers_and_their_links_change_as_they_walk() {
    let walk = example("walk");
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../skein-common/tests/fixtures");
    let check = |extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
            .arg("check")
            .arg(&walk)
            .args(["--nodes", "5", "--node-config"])
            .arg(&config)
            .args(extra)
            .output()
            .expect("skein-sim runs");
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let out = check(&[]);
    let nodes: Vec<&str> = out.lines().collect();
    assert!(
        nodes[1].ends_with(
            "random waypoint from (500, 500) at 1.5 m in (0, 0)–(1000, 1000), 3–6 km/h, pauses 0–60 s"
        ),
        "{out}"
    );
    assert!(
        nodes[2..6]
            .iter()
            .all(|l| l.contains("group 1 #") && l.contains("random waypoint from (")),
        "{out}"
    );
    // The links, at t = 0 and 5 minutes later: band, direction, received power, SNR.
    let links = |at: &str| -> Vec<String> {
        check(&["--links", "--at", at])
            .lines()
            .skip_while(|l| !l.starts_with("links at"))
            .skip(1)
            .map(str::to_owned)
            .collect()
    };
    let (start, later) = (links("0"), links("300"));
    assert_eq!(start.len(), 2 * 5 * 4, "both bands, every ordered pair");
    assert_ne!(start, later, "they walked");
    assert_eq!(later, links("300"), "the same walks every time");
}
