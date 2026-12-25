// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `skein-sim check`'s printout, as it printed it before it moved here (S2.43).

use skein_common::fixtures::PROFILES_JSON;
use skein_common::testing::{node_id, secs};

use super::*;
use crate::scenario::Scenario;
use crate::testing::static_node;

/// The run of nodes 1 and 4, 150 m apart on the ground with their EUDs, as the link budget's
/// reference has them (seed 7, mesh "alpha"), and node 9 flying (`uas`: no mesh5, 05 A4): a link
/// degraded, a jammer and a cut, a probe from 1 to 4, and two asserts on it.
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
        .default_run()
}

#[test]
fn the_printout_says_the_run_then_how_each_node_moves_then_its_events_flows_and_asserts() {
    assert_eq!(
        printout(&run(), &Listing::Nodes).expect("printed"),
        "printout: 3 nodes, 60 s, seed 7\n  \
         1  node            static (0, 0) at 1.5 m\n  \
         4  node            static (150, 0) at 1.5 m\n  \
         9  node            static (0, 150) at 1.5 m\n\
         events:\n  \
         10 s: link_degrade 1–4 on mesh24 by 3 dB\n  \
         20 s: jam_band on node 4, mesh24, at -91 dBm, for 10 s\n  \
         20 s: link_cut 1–4 on mesh5\n\
         traffic:\n  \
         p: probe from node 1 to node 4, 64 B every 20 ms\n\
         asserts:\n  \
         arrives: delivered of flow p: rate >= 0.9\n  \
         quick: delay_s of flow p: p(95) < 0.05, max < 1\n"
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
    let links: Vec<&str> = out
        .lines()
        .skip_while(|line| !line.starts_with("links at"))
        .take_while(|&line| line != "events:")
        .collect();
    // The reference's 150-m link on mesh24, 3 dB more loss both ways, and less again into node 4
    // with the jammer near it; mesh5 cut, and node 9 without it.
    assert_eq!(
        links,
        [
            "links at t = 20 s (SNR over 20 MHz; shadowing from seed 7; no card limit, as without \
             radios; the events in force then):",
            "  mesh24    1 -> 4      -87.45 dBm    1 dB  (degraded by 3 dB, jammed at -91 dBm)",
            "  mesh24    1 -> 9      -77.91 dBm   13 dB",
            "  mesh24    4 -> 1      -87.45 dBm    4 dB  (degraded by 3 dB)",
            "  mesh24    4 -> 9      -82.53 dBm    8 dB",
            "  mesh24    9 -> 1      -77.91 dBm   13 dB",
            "  mesh24    9 -> 4      -82.53 dBm    5 dB  (jammed at -91 dBm)",
            "  mesh5     1 -> 4    cut: -10 dB",
            "  mesh5     4 -> 1    cut: -10 dB",
        ],
        "{out}"
    );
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
