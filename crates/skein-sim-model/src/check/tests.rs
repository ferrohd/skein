// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `skein-sim check`'s printout, as it printed it before it moved here (S2.43).

use insta::assert_snapshot;
use skein_common::testing::{node_id, secs};
use skein_config::fixtures::PROFILES_JSON;

use super::*;
use crate::scenario::Scenario;
use crate::testing::static_node;

/// The run of nodes 1 and 4, 150 m apart on the ground with their EUDs, as the link budget's
/// reference has them (seed 7, mesh "alpha"), and node 9 flying (`uas`: no mesh5, 05 A4): a link
/// degraded, a link gray (ADR-204), a jammer and a cut, a probe from 1 to 4, and two asserts on it.
fn run() -> Run {
    let eud = "eud = { attached = true }\n";
    let text = format!(
        "name = \"printout\"\nduration_s = 60\nseed = 7\n\
         [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"alpha\"\n\
         {}{eud}{}{eud}\
         [[nodes]]\nid = 9\ntrajectory = {{ kind = \"static\", pos = [0.0, 150.0], height_m = 1.5 }}\n\
         [nodes.settings]\nnode.mounting = \"uas\"\n\
         [[events]]\nat_s = 10\nkind = \"link_degrade\"\nnodes = [1, 4]\nband = \"mesh24\"\n\
         attenuation_db = 3\n\
         [[events]]\nat_s = 15\nkind = \"link_gray\"\nnodes = [4, 9]\n\
         [[events]]\nat_s = 20\nkind = \"jam_band\"\nnode = 4\nband = \"mesh24\"\n\
         interference_dbm = -91\nduration_s = 10\n\
         [[events]]\nat_s = 20\nkind = \"link_cut\"\nnodes = [4, 1]\nband = \"mesh5\"\n\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 4\n\
         [[assert]]\nname = \"arrives\"\nmetric = \"delivered\"\nflow = \"p\"\n\
         thresholds = [\"rate >= 0.9\"]\n\
         [[assert]]\nname = \"quick\"\nmetric = \"delay_s\"\nflow = \"p\"\n\
         thresholds = [\"p(95) < 0.05\", \"max < 1\"]\n",
        static_node(1, 0.0),
        static_node(4, 150.0),
    );
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run()
}

/// Compares `text`, a printout or a part of one, with its snapshot `name`, as skein-static-mesh's
/// `assert_file` does (`src/render/tests.rs`), which another crate's tests cannot reach: insta
/// compares a text without its trailing whitespace and with CRLF as LF, and should that differ, also
/// without the line breaks and the `---` line it starts with (`SnapshotContents::eq`:
/// `matches_latest`, then `matches_legacy`), so what they leave out is checked here: every line ends
/// in LF, the last one too, nothing follows it, and no line break or `---` line comes before the
/// first.
fn assert_printout(name: &str, text: &str) {
    assert_eq!(
        text.trim_end().replace("\r\n", "\n") + "\n",
        text,
        "{name}: LF line ends, one at the end"
    );
    assert!(
        !text.starts_with(['\n', '\r']) && !text.starts_with("---\n"),
        "{name}: a line break or `---` line before the first line:\n{text}"
    );
    assert_snapshot!(name, text);
}

#[test]
fn the_printout_says_the_run_then_how_each_node_moves_then_its_events_flows_and_asserts() {
    assert_printout(
        "printout",
        &printout(&run(), &Listing::Nodes).expect("printed"),
    );
}

/// A chain that grows with the run's size (ADR-195): a probe from its first member to its last, its
/// last crashed and back, and a member of a field drawn to reboot.
fn chain(nodes: Option<u8>) -> Run {
    let text = "name = \"chain\"\nduration_s = 60\nseed = 7\nnode_count = 5\n\
         [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\n\
         [[groups]]\nname = \"field\"\ncount = 2\n\
         placement = { kind = \"grid\", origin = [0.0, 500.0], spacing_m = 50.0, height_m = 1.5 }\n\
         [[groups]]\nname = \"chain\"\ncount = \"rest\"\neud = { attached = true }\n\
         placement = { kind = \"chain\", start = [0.0, 0.0], spacing_m = 71.0, height_m = 1.5 }\n\
         [[events]]\nat_s = 30\nkind = \"crash\"\nnode = { group = \"chain\", member = \"last\" }\n\
         [[events]]\nat_s = 40\nkind = \"node_up\"\nnode = { group = \"chain\", member = \"last\" }\n\
         [[events]]\nat_s = 50\nkind = \"reboot\"\nnode = { group = \"field\", drawn = 1 }\n\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\n\
         from = { group = \"chain\", member = \"first\" }\nto = { group = \"chain\", member = \"last\" }\n";
    let scenario = Scenario::from_text(text).unwrap_or_else(|e| panic!("{e}"));
    match nodes {
        None => scenario.into_default_run(),
        Some(n) => scenario
            .run_of(crate::testing::node_count(n))
            .unwrap_or_else(|e| panic!("{e}")),
    }
}

#[test]
fn the_printout_names_each_member_a_table_names_with_its_node_in_this_run() {
    assert_printout(
        "chain-default",
        &printout(&chain(None), &Listing::Nodes).expect("printed"),
    );
    assert_printout(
        "chain-of-7",
        &printout(&chain(Some(7)), &Listing::Nodes).expect("printed"),
    );
}

#[test]
fn with_an_images_configuration_each_node_says_what_its_bands_would_do() {
    let out = printout(&run(), &Listing::Verdicts(ImageConfig::reference())).expect("printed");
    let lines: Vec<&str> = out.lines().collect();
    // Each verdict in a column of 30.
    assert_eq!(
        lines[1..5],
        [
            "  1  node            mesh24 run                             \
             mesh5 run                             static (0, 0) at 1.5 m",
            "  4  node            mesh24 run                             \
             mesh5 run                             static (150, 0) at 1.5 m",
            "  9  node            mesh24 run                             \
             mesh5 down (mounting-forbids-band)    static (0, 150) at 1.5 m",
            "events:",
        ],
        "{out}"
    );
}

#[test]
fn with_the_links_each_direction_says_its_budget_and_what_the_events_in_force_do_to_it() {
    let listing = Listing::Links {
        image: ImageConfig::reference(),
        at: secs(20.0),
    };
    let out = printout(&run(), &listing).expect("printed");
    let start = out.find("links at ").expect("the links");
    let end = out.find("events:\n").expect("then the events");
    // The reference's 150-m link on mesh24, 3 dB more loss both ways, and less again into node 4
    // with the jammer near it; mesh5 cut, and node 9 without it.
    assert_printout("links-at-20-s", &out[start..end]);
}

#[test]
fn a_node_that_cannot_read_its_configuration_fails_the_printout() {
    let image = ImageConfig::new(
        "[node]\nno_such_key = 1\n".to_owned(),
        PROFILES_JSON.to_owned(),
    );
    let failed = printout(&run(), &Listing::Verdicts(image)).expect_err("unreadable");
    assert!(
        matches!(failed, CheckError::NodeConfig { node, .. } if node == node_id(1)),
        "the first node: {failed:?}"
    );
    assert_eq!(failed.to_string(), "node 1");
}
