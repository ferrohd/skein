// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of comparison files: what a valid one holds, and every problem of an invalid one at its
//! place.

use rstest::rstest;

use super::*;
use crate::records::{FlowRecords, StreamSecond};
use crate::scenario::{MetricKind, TrendKind};
use crate::testing::{flow_name, node_count, static_node};

/// A scenario named `name` of nodes 1 and 4, both with EUDs, and the flows `traffic`.
fn scenario(name: &str, traffic: &str) -> String {
    format!(
        "name = \"{name}\"\nduration_s = 120\nseed = 1\n{}eud = {{ attached = true }}\n\
         {}eud = {{ attached = true }}\n{traffic}",
        static_node(1, 0.0),
        static_node(4, 100.0)
    )
}

/// A bulk flow from node 1 to node 4, named `bulk`.
const BULK: &str = "[[traffic]]\nkind = \"bulk\"\nname = \"bulk\"\nfrom = 1\nto = 4\n";

/// The scenario files of variants `dual` and `mesh24`, each with [`BULK`].
fn files() -> Vec<(String, String)> {
    vec![
        ("dual.toml".to_owned(), scenario("chain-dual", BULK)),
        ("mesh24.toml".to_owned(), scenario("chain-mesh24", BULK)),
    ]
}

/// The variants `dual` and `mesh24`, then `compares`.
fn text(compares: &str) -> String {
    format!(
        "name = \"band-gain\"\n\
         [variants]\ndual = {{ scenario = \"dual.toml\" }}\nmesh24 = {{ scenario = \"mesh24.toml\" }}\n\
         {compares}"
    )
}

/// T2's comparison: the dual band's median throughput against `mesh24`'s.
const GAIN: &str = "[[compare]]\nname = \"gain\"\nmetric = \"throughput_mbps\"\nflow = \"bulk\"\n\
     start_s = 30\naggregation = \"med\"\nvariant = \"dual\"\nbaselines = [\"mesh24\"]\n\
     thresholds = [\"ratio >= 1.5\"]\n";

fn load(text: &str, files: &[(String, String)]) -> Result<Comparisons, ComparisonsLoadError> {
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    Comparisons::from_text(text, &files)
}

/// The kinds of `text`'s problems, in the file's order.
fn problems(text: &str, files: &[(String, String)]) -> Vec<&'static str> {
    match load(text, files) {
        Ok(_) => panic!("valid:\n{text}"),
        Err(ComparisonsLoadError::Invalid(invalid)) => invalid.kinds(),
        Err(e @ ComparisonsLoadError::Read { .. }) => panic!("{e}"),
    }
}

#[test]
fn a_valid_file_holds_its_variants_and_its_comparisons() {
    let loaded = load(&text(GAIN), &files()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(loaded.name().as_str(), "band-gain");
    let variants: Vec<(&str, &str)> = loaded
        .variants()
        .iter()
        .map(|(name, variant)| (name.as_str(), variant.scenario().name().as_str()))
        .collect();
    assert_eq!(
        variants,
        [("dual", "chain-dual"), ("mesh24", "chain-mesh24")]
    );
    let compare = loaded.compares().first();
    assert_eq!(
        compare.metric().kind(),
        MetricKind::Trend(TrendKind::ThroughputMbps)
    );
    assert_eq!(
        compare.to_string(),
        "gain: med of throughput_mbps of flow bulk, from 30 s: dual against mesh24: ratio >= 1.5"
    );
}

#[test]
fn a_run_is_put_in_the_variant_of_its_scenario() {
    let loaded = load(&text(GAIN), &files()).unwrap_or_else(|e| panic!("{e}"));
    let name = |text: &str| ScenarioName::try_from(text.to_owned()).expect("a name");
    let of = |scenario: &str| loaded.variant_of(&name(scenario)).map(|(v, _)| v.as_str());
    assert_eq!(of("chain-mesh24"), Some("mesh24"));
    assert_eq!(of("chain-dual"), Some("dual"));
    assert_eq!(of("chain"), None);
}

/// The default run of the scenario `text`.
fn run_of(text: &str) -> Run {
    Scenario::from_text(text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run()
}

#[test]
fn a_run_of_a_variants_scenario_is_compared_as_a_run_of_that_variant() {
    let loaded = load(&text(GAIN), &files()).unwrap_or_else(|e| panic!("{e}"));
    let run = run_of(&scenario("chain-mesh24", BULK));
    let comparable = loaded
        .fit(&run, node_count(2))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(comparable.variant().as_str(), "mesh24");
    assert!(
        std::ptr::eq(comparable.run(), &raw const run),
        "the run it fits"
    );
    let metrics: Vec<MetricKind> = comparable.metrics().map(MetricRef::kind).collect();
    assert_eq!(metrics, [MetricKind::Trend(TrendKind::ThroughputMbps)]);
}

/// Variant `dual`'s name.
fn dual() -> VariantName {
    VariantName::try_from("dual".to_owned()).expect("a name")
}

#[rstest]
#[case::of_no_variants_scenario(
    scenario("chain", BULK),
    2,
    Incomparable::NoVariant {
        scenario: ScenarioName::try_from("chain".to_owned()).expect("a name"),
        comparisons: ComparisonName::try_from("band-gain".to_owned()).expect("a name"),
    }
)]
#[case::of_other_flows(
    scenario("chain-dual", ""),
    2,
    Incomparable::Unlike { variant: dual(), source: Unlike::Fit(Misfit::Flows) }
)]
#[case::of_other_nodes(
    format!(
        "name = \"chain-dual\"\nduration_s = 120\nseed = 1\n{}eud = {{ attached = true }}\n\
         {}eud = {{ attached = true }}\n{}",
        static_node(1, 0.0),
        static_node(5, 100.0),
        BULK.replace("to = 4", "to = 5")
    ),
    2,
    Incomparable::Unlike { variant: dual(), source: Unlike::Fit(Misfit::Nodes) }
)]
#[case::of_a_size_the_variant_has_not(
    scenario("chain-dual", BULK) + &static_node(7, 200.0),
    3,
    Incomparable::Size(RebuildError::NotItsScenario { nodes: node_count(3), scenario: node_count(2) })
)]
#[case::of_another_duration(
    scenario("chain-dual", BULK).replace("duration_s = 120", "duration_s = 60"),
    2,
    Incomparable::Unlike {
        variant: dual(),
        source: Unlike::Duration { run: Duration::from_secs(60), variant: Duration::from_secs(120) },
    }
)]
fn a_run_unlike_its_variants_run_is_not_compared(
    #[case] run: String,
    #[case] size: u8,
    #[case] expected: Incomparable,
) {
    let loaded = load(&text(GAIN), &files()).unwrap_or_else(|e| panic!("{e}"));
    let run = run_of(&run);
    assert_eq!(loaded.fit(&run, node_count(size)).err(), Some(expected));
}

/// Scenario `name` of [`scenario`]'s nodes and a chain of the rest, 4 nodes by default.
fn scalable(name: &str) -> String {
    scenario(name, BULK).replace("seed = 1\n", "seed = 1\nnode_count = 4\n")
        + "[[groups]]\ncount = \"rest\"\n\
           placement = { kind = \"chain\", start = [0.0, 500.0], spacing_m = 100.0, height_m = 1.5 }\n"
}

#[test]
fn a_run_given_another_size_than_its_own_is_refused_for_its_nodes() {
    let files = [
        ("dual.toml".to_owned(), scalable("chain-dual")),
        ("mesh24.toml".to_owned(), scalable("chain-mesh24")),
    ];
    let loaded = load(&text(GAIN), &files).unwrap_or_else(|e| panic!("{e}"));
    let run = Scenario::from_text(&scalable("chain-dual"))
        .unwrap_or_else(|e| panic!("{e}"))
        .run_of(node_count(5))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        loaded.fit(&run, node_count(4)).err(),
        Some(Incomparable::Unlike {
            variant: dual(),
            source: Unlike::Fit(Misfit::Nodes),
        }),
        "the variant's run of 4 nodes has not the run's fifth"
    );
    assert!(loaded.fit(&run, node_count(5)).is_ok(), "its own size");
}

#[test]
fn a_comparable_runs_values_are_each_comparisons_aggregation_of_its_samples() {
    let loaded = load(&text(GAIN), &files()).unwrap_or_else(|e| panic!("{e}"));
    let run = run_of(&scenario("chain-dual", BULK));
    let comparable = loaded
        .fit(&run, node_count(2))
        .unwrap_or_else(|e| panic!("{e}"));
    let second = |t: u64, bytes: u64| StreamSecond {
        t: Duration::from_secs(t),
        bytes,
    };
    let measured = Measurements {
        end: Duration::from_secs(120),
        flows: BTreeMap::from([(
            flow_name("bulk"),
            FlowRecords::Stream(vec![
                second(30, 9_000_000),
                second(31, 1_000_000),
                second(32, 2_000_000),
                second(33, 3_000_000),
            ]),
        )]),
        ..Measurements::default()
    };
    // `gain` takes the seconds from 30 s, which start at 30, 31 and 32 s: 8, 16 and 24 Mb/s.
    assert_eq!(comparable.values(&measured), Ok(vec![Some(16.0)]));
    assert_eq!(
        comparable.values(&Measurements::default()),
        Err(VerdictError::NoRecords(flow_name("bulk")))
    );
}

#[test]
fn a_comparison_without_a_name_or_thresholds_is_named_by_its_metric_and_reported() {
    let compares = "[[compare]]\nmetric = \"throughput_mbps\"\nflow = \"bulk\"\naggregation = \"avg\"\n\
         variant = \"dual\"\nbaselines = [\"mesh24\"]\n";
    let loaded = load(&text(compares), &files()).unwrap_or_else(|e| panic!("{e}"));
    let compare = loaded.compares().first();
    assert_eq!(compare.name().as_str(), "throughput-mbps-1");
    assert_eq!(compare.thresholds(), []);
    assert_eq!(
        compare.to_string(),
        "throughput-mbps-1: avg of throughput_mbps of flow bulk: dual against mesh24, reported"
    );
}

#[rstest]
#[case::a_variant_not_declared(
    &GAIN.replace("variant = \"dual\"", "variant = \"dual5\""),
    &["variant-unused", "not-a-variant"]
)]
#[case::a_baseline_not_declared(
    &GAIN.replace("[\"mesh24\"]", "[\"mesh24\", \"mesh5\"]"),
    &["not-a-variant"]
)]
#[case::no_baselines(&GAIN.replace("[\"mesh24\"]", "[]"), &["variant-unused", "no-baselines"])]
#[case::the_variant_among_its_baselines(
    &GAIN.replace("[\"mesh24\"]", "[\"mesh24\", \"dual\"]"),
    &["baseline-is-variant"]
)]
#[case::a_baseline_twice(
    &GAIN.replace("[\"mesh24\"]", "[\"mesh24\", \"mesh24\"]"),
    &["baseline-twice"]
)]
#[case::an_aggregation_of_a_rate_on_numbers(
    &GAIN.replace("\"med\"", "\"rate\""),
    &["aggregation-not-for-samples"]
)]
#[case::a_flow_no_variant_has(
    &GAIN.replace("flow = \"bulk\"", "flow = \"probe\""),
    &["not-a-flow", "not-a-flow"]
)]
#[case::a_node_no_variant_has(
    &GAIN.replace("flow = \"bulk\"", "flow = \"bulk\"\nreceiver = 7"),
    &["not-a-node", "not-a-node"]
)]
#[case::a_window_after_the_runs(
    &GAIN.replace("start_s = 30", "start_s = 300"),
    &["assert-starts-after-the-end", "assert-starts-after-the-end"]
)]
#[case::a_name_taken(&format!("{GAIN}{GAIN}"), &["compare-name-taken"])]
fn a_comparison_that_cannot_be_judged_is_refused(
    #[case] compares: &str,
    #[case] expected: &[&str],
) {
    assert_eq!(problems(&text(compares), &files()), expected);
}

#[test]
fn a_variant_whose_scenario_cannot_be_loaded_is_refused() {
    let mut files = files();
    files.pop();
    assert_eq!(problems(&text(GAIN), &files), ["variant-scenario-invalid"]);
}

/// The comparison names only those two variants: it is left out without a problem of its own, and
/// the file has a comparison, so no `no-compares` either.
#[test]
fn a_comparison_whose_variants_all_failed_to_load_adds_no_problem_to_theirs() {
    assert_eq!(
        problems(&text(GAIN), &[]),
        ["variant-scenario-invalid", "variant-scenario-invalid"]
    );
}

#[test]
fn two_variants_of_one_scenario_are_refused_as_their_runs_cannot_be_told_apart() {
    let mut files = files();
    files[1].1 = scenario("chain-dual", BULK);
    assert_eq!(problems(&text(GAIN), &files), ["variant-same-scenario"]);
}

#[test]
fn variants_whose_runs_do_not_have_the_same_flows_are_refused() {
    let mut files = files();
    files[1].1 = scenario(
        "chain-mesh24",
        &format!("{BULK}[[traffic]]\nkind = \"probe\"\nfrom = 1\nto = 4\n"),
    );
    assert_eq!(problems(&text(GAIN), &files), ["variant-misfit"]);
}

#[test]
fn a_variant_no_comparison_names_is_refused() {
    let mut files = files();
    files.push(("mesh5.toml".to_owned(), scenario("chain-mesh5", BULK)));
    let text = text(GAIN).replace(
        "[[compare]]",
        "mesh5 = { scenario = \"mesh5.toml\" }\n[[compare]]",
    );
    assert_eq!(problems(&text, &files), ["variant-unused"]);
}

#[test]
fn a_file_without_comparisons_is_refused() {
    let text = "name = \"band-gain\"\n[variants]\n";
    assert_eq!(problems(text, &files()), ["no-compares"]);
}

#[rstest]
#[case::an_unknown_key(&GAIN.replace("aggregation", "aggregate"))]
#[case::an_equal_threshold(&GAIN.replace("ratio >= 1.5", "ratio == 1.5"))]
#[case::an_unknown_aggregation(&GAIN.replace("\"med\"", "\"mean\""))]
#[case::a_variant_name_that_is_no_word_list(&GAIN.replace("variant = \"dual\"", "variant = \"Dual\""))]
fn a_value_that_is_not_one_is_refused_where_it_is_read(#[case] compares: &str) {
    assert_eq!(problems(&text(compares), &files()), ["toml"]);
}

#[test]
fn every_problem_is_shown_on_its_own_line_at_its_place() {
    let compares = GAIN.replace("[\"mesh24\"]", "[]");
    let error = load(&text(&compares), &files()).expect_err("invalid");
    let lines: Vec<String> = error.to_string().lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        [
            "comparison.toml:4:10: variant mesh24 is compared by no [[compare]]",
            "comparison.toml:5:1: the list of baselines is empty",
        ]
    );
    assert_eq!(error.kind(), "comparison-invalid");
}

#[test]
fn a_selection_problem_names_the_variant_whose_scenario_has_it() {
    let compares = GAIN.replace("flow = \"bulk\"", "flow = \"probe\"");
    let error = load(&text(&compares), &files()).expect_err("invalid");
    let first = error.to_string().lines().next().map(str::to_owned);
    assert_eq!(
        first.as_deref(),
        Some(
            "comparison.toml:5:1: in variant dual's scenario: throughput_mbps: the scenario has no \
             flow probe"
        )
    );
}
