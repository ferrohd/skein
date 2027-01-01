// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The example scenarios of `skein-sim-model` (S2.05a and S2.05b acceptance) and scenario files
//! with the `skein-sim check` command, and the testbed's preparation of a run.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use insta::assert_snapshot;
use skein_common::identity::NodeId;
use skein_common::testing::node_id;
use skein_config::fixtures::DEFAULTS_TOML;
use skein_profiles::fixtures::PROFILES_JSON;
use skein_sim::testbed::session::{self, Paths, RunError};
use skein_sim::testbed::{LinkState, Netns, NodeBed};
use skein_sim_model::examples;
use skein_sim_model::scenario::Scenario;

use self::common::{Outcome, fresh, skein_sim};

mod common;

fn example(name: &str) -> PathBuf {
    examples::dir().join(format!("{name}.toml"))
}

/// A node system as simhost links it, in a fresh directory of the target's temporary directory: a
/// directory whose `etc/skein` holds `defaults_toml` and skein-profiles' `profiles.json`, and
/// the link to it, which simhost's other paths go with.
fn node_system(test_name: &str, defaults_toml: &str) -> Paths {
    let dir = fresh(test_name);
    let config = dir.join("nixos-system/etc/skein");
    fs::create_dir_all(&config).expect("test node system");
    fs::write(config.join("defaults.toml"), defaults_toml).expect("defaults.toml");
    fs::write(config.join("profiles.json"), PROFILES_JSON).expect("profiles.json");
    let link = dir.join("node-system");
    std::os::unix::fs::symlink(dir.join("nixos-system"), &link).expect("link");
    Paths {
        node_system: link,
        ..Paths::simhost()
    }
}

/// A node image's `/etc/skein`, as `--node-config` reads it, in a fresh directory of the target's
/// temporary directory: the reference node's `defaults.toml` and `profiles.json`.
fn image_config(test_name: &str) -> PathBuf {
    let dir = fresh(&format!("{test_name}-image"));
    fs::write(dir.join("defaults.toml"), DEFAULTS_TOML).expect("defaults.toml");
    fs::write(dir.join("profiles.json"), PROFILES_JSON).expect("profiles.json");
    dir
}

/// A scenario file in a fresh directory of the target's temporary directory.
fn scenario_file(test_name: &str, text: &str) -> PathBuf {
    let path = fresh(test_name).join("scenario.toml");
    fs::write(&path, text).expect("test scenario");
    path
}

#[test]
fn a_prepared_run_gives_each_node_two_radios_an_eud_link_where_it_has_an_eud_and_a_container() {
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .into_default_run();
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
    assert_eq!((attached, detached, none), (vec![node_id(1)], 9, 10));
}

#[test]
fn a_run_needs_a_node_system_whose_configuration_every_node_can_read() {
    let run = Scenario::load(&example("mixed"))
        .expect("valid")
        .into_default_run();
    let paths = Paths {
        node_system: Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-node-system"),
        ..Paths::simhost()
    };
    let missing = session::prepare(&run, &paths).expect_err("no node system");
    assert_eq!(missing.kind(), "node-system-missing");

    let paths = node_system("unreadable-defaults", "[node]\nno_such_key = 1\n");
    let unreadable = session::prepare(&run, &paths).expect_err("unreadable defaults");
    assert!(
        matches!(unreadable, RunError::NodeConfig { node, .. } if node == node_id(1)),
        "the first node: {unreadable:?}"
    );
    assert_eq!(unreadable.kind(), "defaults-toml-invalid");
}

#[test]
fn check_ends_quietly_when_its_reader_stops_early() {
    // `skein-sim check … | head`: 50 nodes of mixed and every link on both bands, about 300 kB,
    // far more than a pipe holds (64 KiB), so the reader is gone while check still writes.
    let mixed = example("mixed");
    let mut child = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
        .arg("check")
        .arg(&mixed)
        .args(["--nodes", "50", "--links", "--node-config"])
        .arg(image_config(
            "check_ends_quietly_when_its_reader_stops_early",
        ))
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
    let check = |args: &[&str]| skein_sim(["check"].iter().chain(args));
    let chain = example("chain");
    let chain = chain.to_str().expect("UTF-8 path");

    let Outcome {
        code,
        stdout,
        stderr,
    } = check(&[chain, "--nodes", "3"]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.first(), Some(&"chain: 3 nodes, 300 s, seed 7"));
    assert_eq!(lines.len(), 4, "{stdout}");
    assert!(
        lines[3].contains("group 1 #2") && lines[3].contains("(300, 0)"),
        "{stdout}"
    );

    let config = image_config("check_prints_the_run_or_the_problems_and_exits_accordingly");
    let config = config.to_str().expect("UTF-8");
    let Outcome { code, stdout, .. } = check(&[chain, "--node-config", config]);
    assert_eq!(code, Some(0));
    assert!(
        stdout
            .lines()
            .skip(1)
            .all(|l| l.contains("mesh24 run") && l.contains("mesh5 run")),
        "{stdout}"
    );

    let failover = example("gateway-failover");
    let failover = failover.to_str().expect("UTF-8 path");
    let Outcome {
        code,
        stdout,
        stderr,
    } = check(&[failover]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    // insta compares a text without its trailing whitespace and with CRLF as LF, and should that
    // differ, also without the line breaks and the `---` line it starts with
    // (`SnapshotContents::eq`: `matches_latest`, then `matches_legacy`); what they leave out is
    // checked here.
    assert_eq!(
        stdout.trim_end().replace("\r\n", "\n") + "\n",
        stdout,
        "LF line ends, one at the end"
    );
    assert!(
        !stdout.starts_with(['\n', '\r']) && !stdout.starts_with("---\n"),
        "a line break or `---` line before the first line:\n{stdout}"
    );
    // Node 4's route file is in the examples' directory, which is elsewhere in every checkout.
    let examples = examples::dir().to_str().expect("UTF-8 path");
    assert_snapshot!(
        "check-gateway-failover",
        stdout.replace(examples, "[examples]")
    );

    let Outcome { code, stderr, .. } = check(&[failover, "--nodes", "5"]);
    assert_eq!(code, Some(2), "an error (ADR-127)");
    assert!(stderr.contains("has no [[groups]]"), "{stderr}");

    let bad = scenario_file("check-bad", "name = \"x\"\nduration_s = 0\nseed = 0\n");
    let Outcome { code, stderr, .. } = check(&[bad.to_str().expect("UTF-8")]);
    assert_eq!(code, Some(2), "an error (ADR-127)");
    assert!(
        stderr.starts_with(&format!("{}:2:14:", bad.display())),
        "{stderr}"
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
    let path = path.to_str().expect("UTF-8");
    let config = image_config("check_prints_every_link_with_the_references_budget");
    let config = config.to_str().expect("UTF-8");
    let Outcome { code, stdout, .. } =
        skein_sim(["check", path, "--links", "--node-config", config]);
    assert_eq!(code, Some(0));
    let links: Vec<(String, String)> = stdout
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
        "{stdout}"
    );

    // Without the node image's configuration there is no TX power to compute.
    let refused = skein_sim(["check", path, "--links"]);
    assert_eq!(refused.code, Some(2), "a usage error");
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
         [[events]]\nat_s = 20\nkind = \"link_cut\"\nnodes = [4, 1]\nband = \"mesh5\"\n\
         [[events]]\nat_s = 40\nkind = \"link_restore\"\nnodes = [1, 4]\n\
         [[events]]\nat_s = 45\nkind = \"link_gray\"\nnodes = [4, 1]\n",
    );
    let path = path.to_str().expect("UTF-8");
    let config = image_config("check_shows_what_the_events_in_force_do_to_each_link");
    let config = config.to_str().expect("UTF-8");
    let links_at = |at: &str| -> Vec<String> {
        let Outcome { code, stdout, .. } = skein_sim([
            "check",
            path,
            "--links",
            "--at",
            at,
            "--node-config",
            config,
        ]);
        assert_eq!(code, Some(0));
        stdout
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
    // Restored on both bands, then gray (ADR-204): the budget of t = 0, gray both ways on both.
    assert_eq!(
        links_at("45"),
        [
            "mesh24 1 -> 4 -84.45 dBm 7 dB (gray)",
            "mesh24 4 -> 1 -84.45 dBm 7 dB (gray)",
            "mesh5 1 -> 4 -92.5 dBm -2 dB (gray)",
            "mesh5 4 -> 1 -92.5 dBm -2 dB (gray)",
        ]
    );
}

#[test]
fn check_places_a_route_node_where_its_track_is_at_the_time_asked() {
    // gateway-failover: node 4 leaves node 1's site (0, 0) at 60 km/h on routes/convoy.geojson and
    // stops 82.98 s later 1128 m east and 800 m north (GeographicLib), 505 m from node 7.
    let failover = example("gateway-failover");
    let failover = failover.to_str().expect("UTF-8 path");
    let config = image_config("check_places_a_route_node_where_its_track_is_at_the_time_asked");
    let config = config.to_str().expect("UTF-8");
    let check = |extra: &[&str]| {
        skein_sim(
            ["check", failover, "--node-config", config]
                .iter()
                .chain(extra),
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

    let Outcome {
        code,
        stdout,
        stderr,
    } = check(&[]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    let route = stdout
        .lines()
        .find(|l| l.contains("route "))
        .expect("node 4's line");
    assert!(
        route.ends_with(
            "routes/convoy.geojson: 1.38 km at 60 km/h from 0 s, ends at 83.0 s, at 1.5 m"
        ),
        "{route}"
    );

    let Outcome {
        code,
        stdout: start,
        ..
    } = check(&["--links"]);
    assert_eq!(code, Some(0));
    assert!(start.contains("links at t = 0 s"), "{start}");
    let Outcome {
        code, stdout: end, ..
    } = check(&["--links", "--at", "90"]);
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

    let Outcome { code, stderr, .. } = check(&["--links", "--at", "601"]);
    assert_eq!(code, Some(2), "an error (ADR-127)");
    assert!(
        stderr.contains("--at 601 s is after the end of the run (600 s)"),
        "{stderr}"
    );
    let Outcome { code, .. } = check(&["--at", "60"]);
    assert_eq!(code, Some(2), "--at without --links is a usage error");
}

#[test]
fn check_describes_walkers_and_their_links_change_as_they_walk() {
    let walk = example("walk");
    let walk = walk.to_str().expect("UTF-8 path");
    let config = image_config("check_describes_walkers_and_their_links_change_as_they_walk");
    let config = config.to_str().expect("UTF-8");
    let check = |extra: &[&str]| {
        let args = ["check", walk, "--nodes", "5", "--node-config", config];
        let outcome = skein_sim(args.iter().chain(extra));
        assert_eq!(outcome.code, Some(0), "{outcome:?}");
        outcome.stdout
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
