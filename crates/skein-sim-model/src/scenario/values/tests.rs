// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the scenario's own values, each checked as it is deserialized.

use std::iter;

use proptest::prelude::*;
use proptest::sample::Index;
use rstest::rstest;

use super::testing::{broken_word_list, word_list};
use super::*;

#[rstest]
#[case::two_words("gateway-failover", true)]
#[case::one_word("chain", true)]
#[case::a_word_and_a_number("dense-50", true)]
#[case::one_letter("x", true)]
#[case::empty("", false)]
#[case::a_capital("Chain", false)]
#[case::a_trailing_hyphen("chain-", false)]
#[case::a_leading_hyphen("-chain", false)]
#[case::two_hyphens("chain--k", false)]
#[case::a_space("chain k", false)]
#[case::an_underscore("chain_k", false)]
#[case::a_letter_beyond_ascii("chaîne", false)]
#[case::a_path("../x", false)]
fn scenario_names_are_hyphenated_lowercase_words(#[case] name: &str, #[case] valid: bool) {
    assert_eq!(ScenarioName::try_from(name.to_owned()).is_ok(), valid);
}

#[test]
fn a_scenario_name_is_at_most_its_bytes() {
    let longest = "a".repeat(NAME_MAX_BYTES);
    assert!(ScenarioName::try_from(longest.clone()).is_ok());
    assert!(ScenarioName::try_from(longest + "a").is_err());
}

#[test]
fn a_name_is_the_given_one_or_its_default_and_no_two_are_the_same() {
    let mut names = Names::new();
    for (given, default, expected) in [
        (Some("cut"), "probe-1", Ok("cut")),
        (None, "probe-2", Ok("probe-2")),
        (Some("cut"), "probe-3", Err("cut")),
        (Some("probe-5"), "probe-4", Ok("probe-5")),
        (None, "probe-5", Err("probe-5")),
        (Some("probe-2"), "probe-6", Err("probe-2")),
        (None, "probe-7", Ok("probe-7")),
    ] {
        let name = names.name(given.map(str::to_owned), || default.to_owned());
        assert_eq!(
            name.as_deref().map_err(String::as_str),
            expected,
            "{given:?}, else {default}"
        );
    }
}

#[rstest]
#[case::in_a_directory("routes/convoy.geojson", Some("routes/convoy.geojson"))]
#[case::beside_the_scenario("route.geojson", Some("route.geojson"))]
#[case::with_a_dot_and_a_double_slash("./routes//convoy.geojson", Some("routes/convoy.geojson"))]
#[case::with_a_dot_inside("routes/./convoy.geojson", Some("routes/convoy.geojson"))]
#[case::a_trailing_slash("routes/", Some("routes"))]
#[case::two_dots_in_a_name("..geojson", Some("..geojson"))]
#[case::absolute("/srv/routes/convoy.geojson", None)]
#[case::absolute_with_a_double_slash("//convoy.geojson", None)]
#[case::above_the_directory("../convoy.geojson", None)]
#[case::up_and_down_again("routes/../convoy.geojson", None)]
#[case::up_at_the_end("routes/..", None)]
#[case::empty("", None)]
#[case::the_directory_itself(".", None)]
#[case::the_directory_itself_with_a_slash("./", None)]
fn a_route_file_is_a_path_within_the_scenarios_directory(
    #[case] file: &str,
    #[case] kept: Option<&str>,
) {
    let route = RouteFile::try_from(file.to_owned());
    assert_eq!(
        route.as_ref().ok().map(RouteFile::as_path),
        kept.map(Path::new)
    );
    if let Err(error) = route {
        assert_eq!(
            error.to_string(),
            format!(
                "a route file is a path within the scenario's directory: relative, \
                 without `..`, got {file:?}"
            )
        );
    }
}

#[rstest]
#[case::a_word("twenty", "\"twenty\" is not a whole number")]
#[case::a_fraction("1.5", "\"1.5\" is not a whole number")]
#[case::nothing("", "\"\" is not a whole number")]
#[case::zero("0", "a run has 1–254 nodes, one per node ID, got 0")]
#[case::negative("-1", "a run has 1–254 nodes, one per node ID, got -1")]
#[case::beyond_a_u64(
    "99999999999999999999",
    "a run has 1–254 nodes, one per node ID, got 99999999999999999999"
)]
fn a_count_that_is_not_a_number_says_so(#[case] text: &str, #[case] message: &str) {
    let error = text.parse::<NodeCount>().expect_err(text);
    assert_eq!(error.to_string(), message);
}

#[rstest]
#[case::one(1, true)]
#[case::fifty(50, true)]
#[case::every_node_id(254, true)]
#[case::zero(0, false)]
#[case::more_than_the_node_ids(255, false)]
#[case::beyond_a_byte(257, false)]
#[case::negative(-1, false)]
#[case::the_smallest_i64(i64::MIN, false)]
fn a_node_count_is_one_to_the_number_of_node_ids(#[case] n: i64, #[case] valid: bool) {
    assert_eq!(NodeCount::try_from(n).is_ok(), valid);
}

#[test]
fn a_node_count_reads_from_its_digits() {
    assert_eq!("20".parse::<NodeCount>().map(NodeCount::get), Ok(20));
    assert!("twenty".parse::<NodeCount>().is_err());
    assert!("99999999999999999999".parse::<NodeCount>().is_err());
}

#[test]
#[should_panic(expected = "NodeCount must be in NodeCount::RANGE")]
fn a_node_count_for_a_test_panics_outside_its_range() {
    let count = crate::testing::node_count(255);
    panic!("{count} was built");
}

/// What a conversion's value prints as, or its error.
fn text(value: Result<impl std::fmt::Display, impl std::error::Error>) -> Result<String, String> {
    value.map(|v| v.to_string()).map_err(|e| e.to_string())
}

/// The values beyond each storage type are ones a truncating cast would wrap into the range:
/// 65 600 to 64, 2³² + 1 to 1, 259 to 3; -1 to 2³² − 1 for a response.
#[rstest]
#[case::a_node_count(text(NodeCount::try_from(20)), Ok("20"))]
#[case::too_many_nodes(
    text(NodeCount::try_from(255)),
    Err("a run has 1–254 nodes, one per node ID, got 255")
)]
#[case::a_datagram_size(text(DatagramSize::try_from(578)), Ok("578 B"))]
#[case::a_datagram_larger_than_a_frame(
    text(DatagramSize::try_from(1473)),
    Err("a datagram is 24–1472 bytes (one 1500-byte frame), got 1473")
)]
#[case::a_datagram_larger_than_a_u16(
    text(DatagramSize::try_from(65_600)),
    Err("a datagram is 24–1472 bytes (one 1500-byte frame), got 65600")
)]
#[case::a_negative_datagram(
    text(DatagramSize::try_from(-1)),
    Err("a datagram is 24–1472 bytes (one 1500-byte frame), got -1")
)]
#[case::a_response_size(text(ResponseSize::try_from(16_384)), Ok("16384 B"))]
#[case::an_empty_response(
    text(ResponseSize::try_from(0)),
    Err("a response is 1 to 4294967295 bytes, got 0")
)]
#[case::a_response_larger_than_a_u32(
    text(ResponseSize::try_from(1 << 32)),
    Err("a response is 1 to 4294967295 bytes, got 4294967296")
)]
#[case::a_response_a_byte_larger_than_a_u32(
    text(ResponseSize::try_from((1 << 32) + 1)),
    Err("a response is 1 to 4294967295 bytes, got 4294967297")
)]
#[case::a_negative_response(
    text(ResponseSize::try_from(-1)),
    Err("a response is 1 to 4294967295 bytes, got -1")
)]
fn a_bounded_value_prints_in_its_unit_or_says_its_bounds(
    #[case] shown: Result<String, String>,
    #[case] expected: Result<&str, &str>,
) {
    assert_eq!(shown, expected.map(str::to_owned).map_err(str::to_owned));
}

/// `new` checks the range in a `const fn`, and `TryFrom` takes what `new` takes of the integers
/// of the type's width: the plan's values, through either.
#[test]
fn a_byte_is_a_node_count_through_new_and_try_from_exactly_when_in_range() {
    for n in 0..=u8::MAX {
        let wide = i64::from(n);
        assert_eq!(
            NodeCount::new(n).map(NodeCount::get),
            (1..=254).contains(&n).then_some(n),
            "{n}"
        );
        assert_eq!(NodeCount::try_from(wide).ok(), NodeCount::new(n), "{n}");
    }
}

/// As for the bytes above.
#[test]
fn a_u16_is_a_datagram_size_through_new_and_try_from_exactly_when_it_is_24_to_1472() {
    for n in 0..=u16::MAX {
        assert_eq!(
            DatagramSize::new(n).map(DatagramSize::get),
            (24..=1472).contains(&n).then_some(n),
            "{n}"
        );
        assert_eq!(
            DatagramSize::try_from(i64::from(n)).ok(),
            DatagramSize::new(n),
            "{n}"
        );
    }
}

/// As for the bytes above, at the ends of a `u32`.
#[rstest]
#[case::zero(0, false)]
#[case::one_byte(1, true)]
#[case::the_largest_u32(u32::MAX, true)]
fn a_u32_is_a_response_size_through_new_and_try_from_exactly_when_it_is_not_0(
    #[case] n: u32,
    #[case] valid: bool,
) {
    assert_eq!(
        ResponseSize::new(n).map(ResponseSize::get),
        valid.then_some(n)
    );
    assert_eq!(
        ResponseSize::try_from(i64::from(n)).ok(),
        ResponseSize::new(n)
    );
}

#[test]
fn an_absent_bounded_value_takes_no_more_room_than_one() {
    assert_eq!(size_of::<Option<NodeCount>>(), 1);
    assert_eq!(size_of::<Option<DatagramSize>>(), 2);
    assert_eq!(size_of::<Option<ResponseSize>>(), 4);
}

#[rstest]
#[case::a_node_count(
    text(serde_json::from_str::<NodeCount>("255")),
    "a run has 1–254 nodes, one per node ID, got 255"
)]
#[case::a_datagram_size(
    text(serde_json::from_str::<DatagramSize>("23")),
    "a datagram is 24–1472 bytes (one 1500-byte frame), got 23"
)]
#[case::a_response_size(
    text(serde_json::from_str::<ResponseSize>("0")),
    "a response is 1 to 4294967295 bytes, got 0"
)]
#[case::a_scenario_name(
    text(serde_json::from_str::<ScenarioName>(r#""Mixed""#)),
    "a scenario name is lowercase letters and digits in words joined by single hyphens, at \
     most 255 bytes: \"Mixed\""
)]
#[case::a_flow_name(
    text(serde_json::from_str::<FlowName>(r#""squad_ptt""#)),
    "a flow name is lowercase letters and digits in words joined by single hyphens, at most \
     251 bytes: \"squad_ptt\""
)]
fn deserializing_a_value_runs_its_check(
    #[case] result: Result<String, String>,
    #[case] message: &str,
) {
    assert_eq!(result, Err(message.to_owned()));
}

/// A component of a route file that names something: some start with dots (`.hidden`, `..x`,
/// `...`), the names closest to `.` and `..`, which name nothing.
fn route_name() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[a-z0-9_][a-z0-9_.-]{0,8}",
        1 => "[.]{1,3}[a-z0-9_.-]{0,6}",
    ]
    .prop_filter("a name, not `.` or `..`", |c| c != "." && c != "..")
}

/// A relative route file's components, joined by `/`: names and `.`, and after the first some
/// empty ones, so the file may hold `//` or end in `/`.
fn route_components() -> impl Strategy<Value = Vec<String>> {
    let first = prop_oneof![3 => route_name(), 1 => Just(".".to_owned())];
    let then = prop_oneof![
        6 => route_name(),
        2 => Just(".".to_owned()),
        1 => Just(String::new()),
    ];
    (first, prop::collection::vec(then, 0..5))
        .prop_map(|(first, then)| iter::once(first).chain(then).collect())
}

proptest! {
    // The longest names are literals here, not the crate's constants, so a changed constant fails:
    // 255 bytes, a file name's longest; 251 for a flow's, whose file adds `.csv`.
    #[test]
    fn a_scenario_name_of_words_is_taken_up_to_its_longest_and_written_as_it_reads(
        name in word_list(),
    ) {
        let fits = name.len() <= 255;
        let taken = ScenarioName::try_from(name.clone()).map(|n| n.to_string());
        prop_assert_eq!(taken.ok(), fits.then_some(name));
    }

    #[test]
    fn a_flow_name_of_words_is_taken_up_to_its_longest_and_written_as_it_reads(
        name in word_list(),
    ) {
        let fits = name.len() <= 251;
        let taken = FlowName::try_from(name.clone()).map(|n| n.to_string());
        prop_assert_eq!(taken.ok(), fits.then_some(name));
    }

    #[test]
    fn a_broken_word_list_is_no_scenario_or_flow_name(name in broken_word_list()) {
        prop_assert!(ScenarioName::try_from(name.clone()).is_err(), "{}", name);
        prop_assert!(FlowName::try_from(name.clone()).is_err(), "{}", name);
    }

    #[test]
    fn a_relative_route_file_is_its_path_without_its_dots_and_empty_components(
        components in route_components(),
    ) {
        let expected: PathBuf = components.iter().filter(|c| !matches!(c.as_str(), "." | "")).collect();
        let route = RouteFile::try_from(components.join("/"));
        let path = route.ok().map(|route| route.as_path().to_owned());
        prop_assert_eq!(path, (!expected.as_os_str().is_empty()).then_some(expected));
    }

    #[test]
    fn a_route_file_that_climbs_is_refused(components in route_components(), at in any::<Index>()) {
        let mut components = components;
        components.insert(at.index(components.len().saturating_add(1)), "..".to_owned());
        prop_assert!(RouteFile::try_from(components.join("/")).is_err());
    }

    #[test]
    fn an_absolute_route_file_is_refused(components in route_components()) {
        let file = format!("/{}", components.join("/"));
        prop_assert!(RouteFile::try_from(file).is_err());
    }
}
