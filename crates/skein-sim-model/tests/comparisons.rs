// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The example comparison files in `tests/comparisons/` (ADR-173), loaded from their files with
//! their variants' scenarios, whose runs pass the node checks.

use std::fs;
use std::path::PathBuf;

use skein_sim_model::comparison::Comparisons;
use skein_sim_model::examples;
use skein_sim_model::scenario::ImageConfig;

#[test]
fn every_example_comparison_loads_and_its_variants_runs_pass_the_node_checks() {
    let mut comparisons: Vec<PathBuf> = fs::read_dir(examples::comparisons_dir())
        .expect("tests/comparisons")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "toml"))
        .filter(|path| fs::read_to_string(path).is_ok_and(|text| text.contains("[[compare]]")))
        .collect();
    comparisons.sort();
    assert_eq!(comparisons.len(), 1, "{comparisons:?}");
    let image = ImageConfig::reference();
    for path in comparisons {
        let loaded = Comparisons::load(&path).unwrap_or_else(|e| panic!("{e}"));
        for (name, variant) in loaded.variants() {
            for (node, _, assessment) in variant.scenario().default_run().assess(&image) {
                let config = assessment.config();
                assert!(config.is_ok(), "{name} node {node}: {config:?}");
            }
        }
    }
}

#[test]
fn the_band_gain_example_compares_the_dual_band_with_mesh24_alone() {
    let path = examples::comparisons_dir().join("band-gain.toml");
    let loaded = Comparisons::load(&path).unwrap_or_else(|e| panic!("{e}"));
    let compare = loaded.compares().first();
    assert_eq!(
        compare.to_string(),
        "dual-band-gain: med of throughput_mbps of flow bulk, from 100 s for 45 s: dual against \
         mesh24: ratio >= 1.5"
    );
}
