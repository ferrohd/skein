// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of scenario parsing and expansion on scenario texts.
#![expect(
    clippy::arithmetic_side_effects,
    reason = "line numbers and the property's own count of group shares, on small values; an \
              overflow would fail the test"
)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use proptest::prelude::*;
use rstest::rstest;
use skein_common::error::HasKind;
use skein_common::radio::Band;
use skein_common::testing::{assert_text_forms, node_id};
use toml::Table;

use super::*;
use crate::geo::{Area, Point};
use crate::propagation::Propagation;
use crate::testing::{node_count, static_node};
use crate::units::Meters;
use model::Igmp;
use run::Origin;

/// The keys every scenario needs.
pub(super) const HEAD: &str = "name = \"test\"\nduration_s = 60\nseed = 1\n";

/// The example route, from the place of a scenario's `geo_origin` in [`GEO_ORIGIN`].
pub(super) const CONVOY: &str = include_str!("../../tests/scenarios/routes/convoy.geojson");
/// `geo_origin` at the start of [`CONVOY`].
pub(super) const GEO_ORIGIN: &str = "geo_origin = { lat_deg = 41.9028, lon_deg = 12.4964 }\n";

/// Parses a scenario in `/scenarios`, whose route files are `routes/convoy.geojson` ([`CONVOY`]),
/// `routes/point.geojson`, a Point, and `routes/short.geojson`, a LineString whose second position
/// has one number.
pub(super) fn parse(text: &str) -> Result<Scenario, ScenarioError> {
    Scenario::parse(
        text,
        Path::new("/scenarios"),
        &mut |file| match file.to_str() {
            Some("/scenarios/routes/convoy.geojson") => Ok(CONVOY.to_owned()),
            Some("/scenarios/routes/point.geojson") => {
                Ok(r#"{"type": "Point", "coordinates": [12.4964, 41.9028]}"#.to_owned())
            }
            Some("/scenarios/routes/short.geojson") => Ok(
                r#"{"type": "LineString", "coordinates": [[12.4964, 41.9028], [12.51]]}"#
                    .to_owned(),
            ),
            _ => Err(io::Error::new(
                io::ErrorKind::NotFound,
                file.display().to_string(),
            )),
        },
    )
}

/// Node `n` driving `file` at 60 km/h with its antenna at 1.5 m.
/// `area = …` of 1 km² from (0, 0).
const SQUARE_KM: &str = "area = { min = [0.0, 0.0], max = [1000.0, 1000.0] }";

/// Node `n` walking from (0, 0) at 1.5 m: `rest` holds its area, speeds and pauses.
fn walker(n: u8, rest: &str) -> String {
    format!(
        "[[nodes]]\nid = {n}\n\
         trajectory = {{ kind = \"random_waypoint\", pos = [0.0, 0.0], height_m = 1.5, {rest} }}\n"
    )
}

fn route_node(n: u8, file: &str) -> String {
    format!(
        "[[nodes]]\nid = {n}\n\
         trajectory = {{ kind = \"route\", file = \"{file}\", speed_kmh = 60, height_m = 1.5 }}\n"
    )
}

/// An error label and the 1-based line it is reported at.
pub(super) type Located = (&'static str, Option<usize>);

/// A scenario of [`HEAD`], `base` and these tables, and the 1-based line of each table's header.
pub(super) fn with_tables(base: &str, tables: &[String]) -> (String, Vec<usize>) {
    let mut text = format!("{HEAD}{base}");
    let mut lines = Vec::new();
    for table in tables {
        lines.push(text.lines().count() + 1);
        text.push_str(table);
    }
    (text, lines)
}

/// The label and 1-based line of each error of a scenario text, in order.
pub(super) fn errors(text: &str) -> Vec<Located> {
    let line = |span: Option<Range<usize>>| span.map(|s| report::line_column(text, s.start).0);
    match parse(text) {
        Ok(_) => Vec::new(),
        Err(ScenarioError::Toml(e)) => vec![("toml", line(e.span()))],
        Err(ScenarioError::Invalid(problems)) => problems
            .iter()
            .map(|p| (p.kind().kind(), line(p.span())))
            .collect(),
    }
}

/// The label of each error of a scenario text from [`with_tables`] and the index of the table it
/// is in, in order. The parser reports an error at its value; the checks across values report at
/// the header of the table (asserted).
pub(super) fn errors_by_table(text: &str, headers: &[usize]) -> Vec<(&'static str, usize)> {
    errors(text)
        .into_iter()
        .map(|(label, line)| {
            let line = line.unwrap_or_else(|| panic!("{label} has no line"));
            let index = headers
                .iter()
                .rposition(|&header| header <= line)
                .unwrap_or_else(|| panic!("{label} at line {line}, before the tables:\n{text}"));
            if label != "toml" {
                assert_eq!(
                    line, headers[index],
                    "{label} at its table's header:\n{text}"
                );
            }
            (label, index)
        })
        .collect()
}

/// The `node.toml` of node `n` in `run`, as a table.
fn node_toml(run: &Run, n: u8) -> Table {
    run.nodes()[&node_id(n)]
        .node_toml()
        .as_str()
        .parse()
        .expect("node.toml is TOML")
}

#[test]
fn a_scenario_with_one_node_runs_that_node_with_its_id_in_its_node_toml() {
    let scenario = parse(&format!("{HEAD}{}", static_node(7, 0.0))).expect("valid");
    assert_eq!(scenario.name().as_str(), "test");
    assert_eq!(scenario.duration(), Duration::from_secs(60));
    assert_eq!(scenario.seed().get(), 1);
    assert_eq!(scenario.default_size().get(), 1);
    assert!(!scenario.is_scalable());
    let run = scenario.default_run();
    assert_eq!(
        run.nodes().keys().copied().collect::<Vec<_>>(),
        [node_id(7)]
    );
    let expected: Table = "node.id = 7\n".parse().expect("TOML");
    assert_eq!(node_toml(run, 7), expected);
}

/// A `[[groups]]` table of the rest, in a chain from (0, 0), 100 m apart at 1.5 m.
const GROUPS: &str = "[[groups]]\ncount = \"rest\"\nplacement = { kind = \"chain\", \
                      start = [0.0, 0.0], spacing_m = 100.0, height_m = 1.5 }\n";

#[rstest]
// The parser: one error, at its value.
// ADR-127: thresholds
#[case::an_assert_in_08s_first_form_its_bound_a_key_of_its_own(
    format!(
        "{HEAD}{n}[[assert]]\nmetric = \"default_route_switch_s_max\"\nmax = 30\n",
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(9))]
)]
#[case::an_assert_of_an_unknown_metric(
    format!(
        "{HEAD}{n}[[assert]]\nmetric = \"default_route_switch_s_max\"\n\
         thresholds = [\"max < 30\"]\n",
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(8))]
)]
#[case::name_with_a_capital(
    format!("name = \"Test\"\nduration_s = 60\nseed = 1\n{n}", n = static_node(1, 0.0)),
    vec![("toml", Some(1))]
)]
#[case::zero_duration(
    format!("name = \"test\"\nduration_s = 0\nseed = 1\n{n}", n = static_node(1, 0.0)),
    vec![("toml", Some(2))]
)]
#[case::negative_seed(
    format!("name = \"test\"\nduration_s = 60\nseed = -1\n{n}", n = static_node(1, 0.0)),
    vec![("toml", Some(3))]
)]
#[case::missing_seed(
    format!("name = \"test\"\nduration_s = 60\n{n}", n = static_node(1, 0.0)),
    // A missing key is reported at the table that lacks it: here the file.
    vec![("toml", Some(1))]
)]
#[case::node_id_0(
    format!("{HEAD}{}", static_node(1, 0.0).replace("id = 1", "id = 0")),
    vec![("toml", Some(5))]
)]
#[case::node_id_255(
    format!("{HEAD}{}", static_node(1, 0.0).replace("id = 1", "id = 255")),
    vec![("toml", Some(5))]
)]
#[case::a_coordinate_that_is_not_finite(
    format!("{HEAD}{}", static_node(1, 0.0).replace("[0.0, 0.0]", "[nan, 0.0]")),
    vec![("toml", Some(6))]
)]
#[case::a_position_with_three_coordinates(
    format!("{HEAD}{}", static_node(1, 0.0).replace("[0.0, 0.0]", "[0.0, 0.0, 0.0]")),
    vec![("toml", Some(6))]
)]
#[case::a_negative_height(
    format!("{HEAD}{}", static_node(1, 0.0).replace("height_m = 1.5", "height_m = -1.0")),
    vec![("toml", Some(6))]
)]
#[case::an_unknown_trajectory_kind(
    format!("{HEAD}[[nodes]]\nid = 1\ntrajectory = {{ kind = \"gauss_markov\" }}\n"),
    vec![("toml", Some(6))]
)]
#[case::a_random_waypoint_without_its_pauses(
    format!("{HEAD}{}", walker(1, &format!("{SQUARE_KM}, speed_kmh = [3.0, 6.0]"))),
    vec![("toml", Some(6))]
)]
#[case::an_area_under_1_m_across(
    format!(
        "{HEAD}{}",
        walker(
            1,
            "area = { min = [0.0, 0.0], max = [0.5, 1000.0] }, \
             speed_kmh = [3.0, 6.0], pause_s = [0.0, 30.0]"
        )
    ),
    vec![("toml", Some(6))]
)]
#[case::an_area_with_its_corners_swapped(
    format!(
        "{HEAD}{}",
        walker(
            1,
            "area = { min = [1000.0, 1000.0], max = [0.0, 0.0] }, \
             speed_kmh = [3.0, 6.0], pause_s = [0.0, 30.0]"
        )
    ),
    vec![("toml", Some(6))]
)]
#[case::speeds_from_high_to_low(
    format!(
        "{HEAD}{}",
        walker(
            1,
            &format!("{SQUARE_KM}, speed_kmh = [6.0, 3.0], pause_s = [0.0, 30.0]")
        )
    ),
    vec![("toml", Some(6))]
)]
#[case::a_speed_of_0(
    format!(
        "{HEAD}{}",
        walker(
            1,
            &format!("{SQUARE_KM}, speed_kmh = [0.0, 3.0], pause_s = [0.0, 30.0]")
        )
    ),
    vec![("toml", Some(6))]
)]
#[case::a_negative_pause(
    format!(
        "{HEAD}{}",
        walker(
            1,
            &format!("{SQUARE_KM}, speed_kmh = [3.0, 6.0], pause_s = [-1.0, 30.0]")
        )
    ),
    vec![("toml", Some(6))]
)]
#[case::an_unknown_group_mobility(
    format!(
        "{HEAD}node_count = 2\n{n}[[groups]]\ncount = \"rest\"\n\
         placement = {{ kind = \"random\", {SQUARE_KM}, height_m = 1.5 }}\n\
         mobility = {{ kind = \"reference_point\" }}\n",
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(11))]
)]
#[case::a_route_without_geo_origin(
    format!("{HEAD}{}", route_node(1, "routes/convoy.geojson")),
    vec![("route-without-geo-origin", Some(6))]
)]
#[case::a_route_file_that_cannot_be_read(
    format!("{HEAD}{GEO_ORIGIN}{}", route_node(1, "routes/nowhere.geojson")),
    vec![("route-file-unreadable", Some(7))]
)]
#[case::a_route_file_at_an_absolute_path(
    format!("{HEAD}{GEO_ORIGIN}{}", route_node(1, "/scenarios/routes/convoy.geojson")),
    vec![("toml", Some(7))]
)]
#[case::a_route_file_above_the_scenarios_directory(
    format!(
        "{HEAD}{GEO_ORIGIN}{}",
        route_node(1, "routes/../../scenarios/routes/convoy.geojson")
    ),
    vec![("toml", Some(7))]
)]
#[case::a_route_file_that_is_not_a_route_without_geo_origin(
    format!("{HEAD}{}", route_node(1, "routes/point.geojson")),
    vec![
        ("route-without-geo-origin", Some(6)),
        ("route-not-one-line", Some(6)),
    ]
)]
#[case::a_route_file_with_a_position_of_one_number(
    format!("{HEAD}{GEO_ORIGIN}{}", route_node(1, "routes/short.geojson")),
    vec![("route-short-position", Some(7))]
)]
#[case::a_route_without_the_antennas_height(
    format!(
        "{HEAD}{GEO_ORIGIN}{}",
        route_node(1, "routes/convoy.geojson").replace(", height_m = 1.5", "")
    ),
    vec![("toml", Some(7))]
)]
#[case::geo_origin_off_the_map(
    format!(
        "{HEAD}{}{}",
        GEO_ORIGIN.replace("41.9028", "91.0"),
        route_node(1, "routes/convoy.geojson")
    ),
    vec![("toml", Some(4))]
)]
#[case::an_unknown_trajectory_key(
    format!(
        "{HEAD}{}",
        static_node(1, 0.0).replace("height_m = 1.5", "height_m = 1.5, speed = 1")
    ),
    vec![("toml", Some(6))]
)]
#[case::a_route_at_standstill(
    format!(
        "{HEAD}{GEO_ORIGIN}{}",
        route_node(1, "routes/convoy.geojson").replace("speed_kmh = 60", "speed_kmh = 0")
    ),
    vec![("toml", Some(7))]
)]
#[case::a_settings_typo(
    format!(
        "{HEAD}{n}[nodes.settings]\nnode.mountng = \"ground\"\n",
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(7))]
)]
#[case::the_node_id_in_settings(
    format!("{HEAD}[settings]\nnode.id = 3\n{n}", n = static_node(1, 0.0)),
    vec![("toml", Some(4))]
)]
#[case::an_image_only_setting(
    format!("{HEAD}[settings]\nradio.mesh5.enabled = false\n{n}", n = static_node(1, 0.0)),
    vec![("toml", Some(4))]
)]
#[case::an_unknown_eud_key(
    format!(
        "{HEAD}{n}eud = {{ attached = true, default_route = true }}\n",
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(7))]
)]
#[case::an_unknown_band(
    format!("{HEAD}{n}[bands.mesh6]\nshadowing_db = 1\n", n = static_node(1, 0.0)),
    vec![("toml", Some(7))]
)]
#[case::an_unknown_propagation_model(
    format!("{HEAD}{n}[bands.mesh24]\nmodel = \"friis\"\n", n = static_node(1, 0.0)),
    vec![("toml", Some(8))]
)]
#[case::a_group_of_no_nodes(
    format!(
        "{HEAD}node_count = 2\n{n}{}",
        GROUPS.replace("\"rest\"", "0"),
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(9))]
)]
#[case::a_group_count_that_is_a_word_other_than_rest(
    format!(
        "{HEAD}node_count = 2\n{n}{}",
        GROUPS.replace("\"rest\"", "\"all\""),
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(9))]
)]
#[case::an_unknown_placement_kind(
    format!(
        "{HEAD}node_count = 2\n{n}[[groups]]\ncount = \"rest\"\n\
         placement = {{ kind = \"area\" }}\n",
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(10))]
)]
#[case::a_spacing_of_0(
    format!(
        "{HEAD}node_count = 2\n{n}{}",
        GROUPS.replace("100.0", "0.0"),
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(10))]
)]
#[case::a_node_count_of_255(
    format!("{HEAD}node_count = 255\n{n}{GROUPS}", n = static_node(1, 0.0)),
    vec![("toml", Some(4))]
)]
#[case::a_group_of_more_nodes_than_a_run_can_have(
    format!(
        "{HEAD}node_count = 2\n{n}{}",
        GROUPS.replace("\"rest\"", "255"),
        n = static_node(1, 0.0)
    ),
    vec![("toml", Some(9))]
)]
// The checks across values: every problem, at its place.
#[case::nodes_twice(
    format!(
        "{HEAD}{}{}{}",
        static_node(1, 0.0),
        static_node(2, 1.0),
        static_node(1, 2.0)
    ),
    vec![("duplicate-node-id", Some(11))]
)]
#[case::no_nodes(HEAD.to_owned(), vec![("no-nodes", None)])]
#[case::a_node_count_without_groups(
    format!("{HEAD}node_count = 3\n{n}", n = static_node(1, 0.0)),
    vec![("node-count-without-groups", Some(4))]
)]
#[case::groups_without_a_node_count(
    format!("{HEAD}{n}{GROUPS}", n = static_node(1, 0.0)),
    vec![("groups-without-node-count", Some(7))]
)]
#[case::a_node_count_below_the_fixed_nodes(
    format!(
        "{HEAD}node_count = 3\n{n}{}",
        GROUPS.replace("\"rest\"", "3"),
        n = static_node(1, 0.0)
    ),
    vec![("node-count-does-not-fit", Some(4))]
)]
#[case::two_problems(
    format!(
        "{HEAD}node_count = 3\n{}{}",
        static_node(1, 0.0),
        static_node(1, 1.0)
    ),
    vec![
        // In the file's order.
        ("node-count-without-groups", Some(4)),
        ("duplicate-node-id", Some(9)),
    ]
)]
#[case::a_placement_whose_farthest_member_is_beyond_any_finite_coordinate(
    format!(
        "{HEAD}node_count = 2\n{n}{}",
        GROUPS
            .replace("start = [0.0, 0.0]", "start = [1e308, 0.0]")
            .replace("spacing_m = 100.0", "spacing_m = 1e306"),
        n = static_node(1, 0.0)
    ),
    vec![("placement-out-of-frame", Some(8))]
)]
#[case::a_placement_problem_and_a_size_problem(
    format!(
        "{HEAD}node_count = 1\n{n}{}",
        GROUPS
            .replace("\"rest\"", "1")
            .replace("spacing_m = 100.0", "spacing_m = 1e306"),
        n = static_node(1, 0.0)
    ),
    vec![
        ("node-count-does-not-fit", Some(4)),
        ("placement-out-of-frame", Some(8)),
    ]
)]
fn every_invalid_value_is_reported_at_its_line(
    #[case] text: String,
    #[case] expected: Vec<Located>,
) {
    assert_eq!(errors(&text), expected, "{text}");
}

#[test]
fn groups_take_the_lowest_free_ids_and_place_their_members() {
    let text = format!(
        "{HEAD}node_count = 7\n{}{}\
         [[groups]]\ncount = 2\n\
         placement = {{ kind = \"chain\", start = [0.0, 100.0], spacing_m = 50.0, height_m = 2.0 }}\n\
         [[groups]]\ncount = \"rest\"\n\
         placement = {{ kind = \"grid\", origin = [0.0, 0.0], spacing_m = 10.0, height_m = 1.0 }}\n",
        static_node(2, 0.0),
        static_node(4, 0.0)
    );
    let run = parse(&text).expect("valid").into_default_run();
    let at = |n: u8| match run.nodes()[&node_id(n)].trajectory() {
        Trajectory::Static(p) => (p.point.x.get(), p.point.y.get(), p.height.get()),
        Trajectory::Route(_) | Trajectory::RandomWaypoint { .. } => panic!("node {n} moves"),
    };
    // Explicit nodes keep 2 and 4; the chain takes 1 and 3, the grid of 3 the next free 5, 6, 7.
    assert_eq!(
        run.nodes().keys().map(|i| i.get()).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6, 7]
    );
    assert_eq!((at(1), at(3)), ((0.0, 100.0, 2.0), (50.0, 100.0, 2.0)));
    // Three members: ⌈√3⌉ = 2 columns.
    assert_eq!(
        (at(5), at(6), at(7)),
        ((0.0, 0.0, 1.0), (10.0, 0.0, 1.0), (0.0, 10.0, 1.0))
    );
    let origin = |n: u8| run.nodes()[&node_id(n)].origin().to_string();
    assert_eq!(
        [origin(2), origin(3), origin(7)],
        ["node", "group 1 #1", "group 2 #2"]
    );
}

#[rstest]
#[case::one_each(3, [1, 1, 1])]
#[case::one_more_to_the_first(4, [2, 1, 1])]
#[case::one_more_to_the_first_two(5, [2, 2, 1])]
#[case::three_each(9, [3, 3, 3])]
fn the_groups_that_take_the_rest_share_it_evenly_earlier_ones_first(
    #[case] size: u8,
    #[case] expected: [usize; 3],
) {
    let rest = "[[groups]]\ncount = \"rest\"\n\
                placement = { kind = \"chain\", start = [0.0, 0.0], spacing_m = 1.0, height_m = 1.0 }\n";
    let text = format!("{HEAD}node_count = 3\n{rest}{rest}{rest}");
    let scenario = parse(&text).expect("valid");
    let run = scenario.run_of(node_count(size)).expect("run");
    let mut members = [0; 3];
    for node in run.nodes().values() {
        if let &Origin::Group { group, .. } = node.origin() {
            members[group.get() - 1] += 1;
        }
    }
    assert_eq!(members, expected);
}

/// What a group count's error says it expects.
const EXPECTING_A_GROUP_COUNT: &str = "expected 1–254 nodes, or \"rest\"";

#[rstest]
#[case::a_node_count("3", Ok(GroupCount::Exactly(node_count(3))))]
#[case::the_rest("\"rest\"", Ok(GroupCount::Rest))]
#[case::zero("0", Err(format!("invalid value: integer `0`, {EXPECTING_A_GROUP_COUNT}")))]
#[case::more_than_the_node_ids(
    "255",
    Err(format!("invalid value: integer `255`, {EXPECTING_A_GROUP_COUNT}"))
)]
#[case::another_word(
    "\"all\"",
    Err(format!("invalid value: string \"all\", {EXPECTING_A_GROUP_COUNT}"))
)]
#[case::a_fraction(
    "1.5",
    Err(format!("invalid type: floating point `1.5`, {EXPECTING_A_GROUP_COUNT}"))
)]
fn a_group_count_is_a_node_count_or_the_rest_and_an_error_names_both(
    #[case] value: &str,
    #[case] expected: Result<GroupCount, String>,
) {
    #[derive(serde::Deserialize)]
    struct Group {
        count: GroupCount,
    }
    let read = toml::from_str::<Group>(&format!("count = {value}"))
        .map(|group| group.count)
        .map_err(|e| e.message().to_owned());
    assert_eq!(read, expected);
}

/// A scenario of node 1 alone.
fn fixed() -> Scenario {
    parse(&format!("{HEAD}{}", static_node(1, 0.0))).expect("valid")
}

/// A scenario of 3 nodes: node 1 and a group of 2.
fn grouped() -> Scenario {
    parse(&format!(
        "{HEAD}node_count = 3\n{}[[groups]]\ncount = 2\n\
         placement = {{ kind = \"chain\", start = [0.0, 0.0], spacing_m = 1.0, height_m = 1.0 }}\n",
        static_node(1, 0.0)
    ))
    .expect("valid")
}

#[rstest]
#[case::a_size_for_a_scenario_without_groups(fixed(), 1, "not-scalable")]
#[case::fewer_than_the_fixed_nodes(grouped(), 2, "too-few-nodes")]
#[case::more_than_the_fixed_nodes_no_rest(grouped(), 4, "no-group-takes-the-rest")]
fn a_size_that_does_not_fit_is_refused(
    #[case] scenario: Scenario,
    #[case] size: u8,
    #[case] kind: &str,
) {
    let result = scenario.run_of(node_count(size));
    assert_eq!(result.map(|_| ()).map_err(|e| e.kind()), Err(kind));
}

#[test]
fn a_size_that_fits_runs() {
    assert_eq!(
        grouped()
            .run_of(node_count(3))
            .map(|r| r.nodes().len())
            .ok(),
        Some(3)
    );
}

#[rstest]
#[case::the_default_size_of_a_scenario_with_groups(grouped(), None, Ok(3))]
#[case::the_default_size_of_a_scenario_without(fixed(), None, Ok(1))]
#[case::a_size_that_fits(far_east(), Some(5), Ok(5))]
#[case::a_size_that_does_not_fit(
    grouped(),
    Some(4),
    Err(SizeError::Count(CountError::NoGroupTakesTheRest { count: node_count(4), exact: 3 }))
)]
#[case::a_size_for_a_scenario_without_groups(
    fixed(),
    Some(1),
    Err(SizeError::NotScalable { asked: node_count(1), nodes: node_count(1) })
)]
fn a_run_has_the_size_asked_for_or_the_default_one(
    #[case] scenario: Scenario,
    #[case] size: Option<u8>,
    #[case] nodes: Result<usize, SizeError>,
) {
    let run = scenario.run_of_size(size.map(node_count));
    assert_eq!(run.map(|run| run.nodes().len()), nodes);
}

#[rstest]
#[case::a_size_of_a_scenario_with_groups(far_east(), 5, Ok(5))]
#[case::its_default_size(far_east(), 2, Ok(2))]
#[case::the_one_size_of_a_scenario_without_groups(fixed(), 1, Ok(1))]
#[case::another_size_of_a_scenario_without_groups(
    fixed(),
    2,
    Err(RebuildError::NotItsScenario { nodes: node_count(2), scenario: node_count(1) })
)]
#[case::a_size_that_does_not_fit(
    grouped(),
    4,
    Err(RebuildError::Size(SizeError::Count(CountError::NoGroupTakesTheRest {
        count: node_count(4),
        exact: 3,
    })))
)]
fn a_recorded_run_is_the_scenarios_run_of_the_recorded_size(
    #[case] scenario: Scenario,
    #[case] recorded: u8,
    #[case] nodes: Result<usize, RebuildError>,
) {
    let run = scenario.recorded_run(node_count(recorded));
    assert_eq!(run.map(|run| run.nodes().len()), nodes);
}

#[test]
fn the_error_of_another_recorded_size_names_both_sizes() {
    let error = fixed()
        .recorded_run(node_count(2))
        .expect_err("another size");
    assert_eq!(
        error.to_string(),
        "the run had 2 nodes, and its scenario has 1: not the run's scenario"
    );
}

#[test]
fn the_farthest_step_is_one_less_than_the_number_of_node_ids() {
    let ids = NodeId::all().count();
    assert_eq!(
        usize::try_from(super::load::MAX_STEPS).expect("small") + 1,
        ids
    );
}

/// Node 1 and the rest in a chain from x = 1e307 m: 253 steps of 1e305 m from the start stay
/// finite, so every size runs; 1e306 would not.
fn far_east() -> Scenario {
    let text = format!(
        "{HEAD}node_count = 2\n{}[[groups]]\ncount = \"rest\"\n\
         placement = {{ kind = \"chain\", start = [1e307, 0.0], spacing_m = 1e305, height_m = 1.0 }}\n",
        static_node(1, 0.0)
    );
    parse(&text).expect("valid")
}

#[rstest]
#[case::two_nodes(2)]
#[case::a_hundred_nodes(100)]
#[case::every_node_id(254)]
fn every_run_of_a_loaded_scenario_places_its_members_within_the_frame(#[case] size: u8) {
    let run = far_east().run_of(node_count(size)).expect("fits");
    assert_eq!(run.nodes().len(), usize::from(size));
}

#[test]
fn the_default_run_of_a_loaded_scenario_places_its_members_within_the_frame() {
    assert_eq!(far_east().default_run().nodes().len(), 2);
}

#[test]
fn a_problem_reads_as_its_kind_and_keeps_its_causes() {
    let text = format!(
        "{HEAD}{GEO_ORIGIN}{}",
        route_node(1, "routes/nowhere.geojson")
    );
    let Err(ScenarioError::Invalid(problems)) = parse(&text) else {
        panic!("invalid")
    };
    let problem = problems.first();
    assert_eq!(problem.to_string(), problem.kind().to_string());
    let causes = std::iter::successors(std::error::Error::source(problem), |e| e.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    assert!(!causes.is_empty(), "the route error's causes");
    assert!(
        causes.iter().all(|c| *c != problem.to_string()),
        "no message twice: {causes:?}"
    );
}

#[test]
fn every_node_gets_the_scenarios_settings_merged_with_its_own() {
    let text = format!(
        "{HEAD}node_count = 3\n\
         [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"alpha\"\n\
         {}[nodes.settings]\ngateway.uplink_enabled = true\n\
         [[groups]]\ncount = \"rest\"\n\
         placement = {{ kind = \"chain\", start = [0.0, 0.0], spacing_m = 1.0, height_m = 1.0 }}\n\
         [groups.settings]\nnode.mounting = \"uas\"\n",
        static_node(9, 0.0)
    );
    let run = parse(&text).expect("valid").into_default_run();
    let gateway: Table = "node.profile = \"etsi\"\nnode.mounting = \"ground\"\nnode.id = 9\n\
         mesh.name = \"alpha\"\ngateway.uplink_enabled = true\n"
        .parse()
        .expect("TOML");
    let drone: Table = "node.profile = \"etsi\"\nnode.mounting = \"uas\"\nnode.id = 1\n\
         mesh.name = \"alpha\"\n"
        .parse()
        .expect("TOML");
    assert_eq!(node_toml(&run, 9), gateway);
    assert_eq!(node_toml(&run, 1), drone);
}

#[test]
fn propagation_defaults_to_the_placeholders_and_a_scenario_overrides_key_by_key() {
    let scenario = parse(&format!(
        "{HEAD}{}[bands.mesh5]\nshadowing_db = 10\n",
        static_node(1, 0.0)
    ))
    .expect("valid");
    assert_eq!(
        scenario.bands()[Band::Mesh24],
        Propagation::placeholder(Band::Mesh24)
    );
    let Propagation::LogNormalShadowing {
        exponent,
        shadowing,
    } = scenario.bands()[Band::Mesh5];
    assert_eq!((exponent.get(), shadowing.get()), (3.3, 10.0));
}

#[test]
fn an_eud_sends_igmp_unless_told_otherwise_and_a_route_resolves_against_the_scenario() {
    let text = format!(
        "{HEAD}{GEO_ORIGIN}[[nodes]]\nid = 1\n\
         trajectory = {{ kind = \"route\", file = \"routes/convoy.geojson\", speed_kmh = 60, height_m = 1.5 }}\n\
         eud = {{ attached = true }}\n\
         [[nodes]]\nid = 2\n\
         trajectory = {{ kind = \"static\", pos = [0.0, 0.0], height_m = 1.0 }}\n\
         eud = {{ attached = false, igmp = false }}\n"
    );
    let mut read = Vec::new();
    let scenario = Scenario::parse(&text, Path::new("/s"), &mut |file| {
        read.push(file.to_owned());
        Ok(CONVOY.to_owned())
    })
    .expect("valid");
    assert_eq!(read, [Path::new("/s/routes/convoy.geojson")]);
    let run = scenario.default_run();
    assert_eq!(
        run.nodes()[&node_id(1)].eud(),
        Some(Eud {
            link: EudLink::Attached,
            igmp: Igmp::Joins
        })
    );
    assert_eq!(
        run.nodes()[&node_id(2)].eud(),
        Some(Eud {
            link: EudLink::Detached,
            igmp: Igmp::Never
        })
    );
    let Trajectory::Route(route) = run.nodes()[&node_id(1)].trajectory() else {
        panic!("node 1 follows a route");
    };
    assert_eq!(route.file(), Path::new("/s/routes/convoy.geojson"));
    assert_eq!(
        (route.speed().get(), route.offset(), route.height().get()),
        (60.0, Duration::ZERO, 1.5)
    );
}

#[test]
fn a_scenario_keeps_its_text_and_each_route_file_it_names_once_as_read() {
    // Nodes 1 and 2 name one file in two ways; node 3 another.
    let text = format!(
        "# as written\r\n{HEAD}{GEO_ORIGIN}{}{}{}",
        route_node(1, "routes/convoy.geojson"),
        route_node(2, "./routes//convoy.geojson"),
        route_node(3, "east.geojson")
    );
    let east =
        "{\"type\": \"LineString\",\r\n \"coordinates\": [[12.4964, 41.9028], [12.5, 41.9028]]}";
    let mut read = Vec::new();
    let scenario = Scenario::parse(&text, Path::new("/s"), &mut |file| {
        read.push(file.to_owned());
        match file.to_str() {
            Some("/s/routes/convoy.geojson") => Ok(CONVOY.to_owned()),
            _ => Ok(east.to_owned()),
        }
    })
    .expect("valid");
    assert_eq!(
        read,
        [
            Path::new("/s/routes/convoy.geojson"),
            Path::new("/s/east.geojson")
        ],
        "each file read once"
    );
    assert_eq!(scenario.source(), text);
    let routes: Vec<(&Path, &str)> = scenario
        .routes()
        .map(|(file, text)| (file.as_path(), text))
        .collect();
    assert_eq!(
        routes,
        [
            (Path::new("east.geojson"), east),
            (Path::new("routes/convoy.geojson"), CONVOY)
        ]
    );
    let run = scenario.default_run();
    for n in [1, 2] {
        let Trajectory::Route(route) = run.nodes()[&node_id(n)].trajectory() else {
            panic!("node {n} follows a route");
        };
        assert_eq!(
            route.file(),
            Path::new("/s/routes/convoy.geojson"),
            "node {n}"
        );
    }
}

#[test]
fn a_route_node_drives_from_geo_origin_to_where_geographiclib_puts_the_routes_end() {
    let text = format!(
        "{HEAD}{GEO_ORIGIN}{}",
        route_node(4, "routes/convoy.geojson")
            .replace("speed_kmh = 60", "speed_kmh = 60, offset_s = 30")
    );
    let run = parse(&text).expect("valid").into_default_run();
    let track = run.nodes()[&node_id(4)].track();
    let at = |t: Duration| {
        let p = track.position_at(t);
        (p.point.x.get(), p.point.y.get(), p.height.get())
    };
    // It waits at the route's first point, geo_origin, until offset_s.
    assert_eq!(at(Duration::ZERO), (0.0, 0.0, 1.5));
    assert_eq!(at(Duration::from_secs(30)), (0.0, 0.0, 1.5));
    assert_ne!(at(Duration::from_secs(31)), (0.0, 0.0, 1.5));
    // CartConvert -l 41.9028 12.4964 0 (tools/local-frame-reference): 1128.357 m east, 799.804 m
    // north, 1383.05 m away; at 60 km/h, 82.98 s after it leaves.
    let (x, y, h) = at(Duration::from_secs(600));
    assert!(
        (x - 1128.357).abs() < 1e-3 && (y - 799.804).abs() < 1e-3,
        "{x}, {y}"
    );
    assert_eq!(h, 1.5);
    assert!(
        (track.end().as_secs_f64() - 112.98).abs() < 0.01,
        "{:?}",
        track.end()
    );
}

// As `skein-sim check` prints them (crates/skein-sim/tests/scenarios.rs).
#[rstest]
#[case::standing_still(static_node(1, 300.0), "static (300, 0) at 1.5 m")]
#[case::driving_a_route_from_30_s(
    route_node(1, "routes/convoy.geojson")
        .replace("speed_kmh = 60", "speed_kmh = 60, offset_s = 30"),
    "route /scenarios/routes/convoy.geojson: 1.38 km at 60 km/h from 30 s, ends at 113.0 s, \
     at 1.5 m"
)]
#[case::walking(
    walker(1, &format!("{SQUARE_KM}, speed_kmh = [3.0, 6.0], pause_s = [0.0, 60.0]")),
    "random waypoint from (0, 0) at 1.5 m in (0, 0)–(1000, 1000), 3–6 km/h, pauses 0–60 s"
)]
fn a_trajectory_reads_as_skein_sim_check_prints_it(#[case] node: String, #[case] expected: &str) {
    let run = parse(&format!("{HEAD}{GEO_ORIGIN}{node}"))
        .expect("valid")
        .into_default_run();
    assert_eq!(run.nodes()[&node_id(1)].trajectory().to_string(), expected);
}

#[test]
fn walkers_and_random_places_depend_on_the_seed_and_the_node_id_not_on_the_runs_size() {
    // Node 1 walks; the group takes the rest at random places in 1 km² and walks from there.
    let text = |seed: u64| {
        format!(
            "name = \"walk\"\nduration_s = 600\nseed = {seed}\nnode_count = 20\n{}\
             [[groups]]\ncount = \"rest\"\n\
             placement = {{ kind = \"random\", {SQUARE_KM}, height_m = 1.5 }}\n\
             mobility = {{ kind = \"random_waypoint\", {SQUARE_KM}, speed_kmh = [3.0, 6.0], pause_s = [0.0, 30.0] }}\n",
            walker(
                1,
                &format!("{SQUARE_KM}, speed_kmh = [3.0, 6.0], pause_s = [0.0, 30.0]")
            )
        )
    };
    let scenario = parse(&text(42)).expect("valid");
    let small = scenario.run_of(node_count(5)).expect("5 nodes");
    let large = scenario.default_run();
    for n in 1..=5 {
        assert_eq!(
            small.nodes()[&node_id(n)].track(),
            large.nodes()[&node_id(n)].track(),
            "node {n}"
        );
    }
    let area = Area::new(
        Point::ORIGIN,
        Point {
            x: Meters::try_from(1000.0).expect("metres"),
            y: Meters::try_from(1000.0).expect("metres"),
        },
    )
    .expect("1 km²");
    let starts: Vec<Point> = (2..=20)
        .map(|n| {
            large.nodes()[&node_id(n)].track().waypoints()[0]
                .position
                .point
        })
        .collect();
    assert!(starts.iter().all(|&p| area.contains(p)), "{starts:?}");
    assert!(
        starts.windows(2).all(|w| w[0] != w[1]),
        "every member has its own place"
    );
    for n in 1..=20 {
        let track = large.nodes()[&node_id(n)].track();
        assert!(
            track.end() >= Duration::from_secs(600),
            "node {n} walks to the end"
        );
    }
    // Each node walks on the stream of purpose `mobility` keyed by its own ID (ADR-104).
    for n in [1, 2, 20] {
        let Trajectory::RandomWaypoint { start, model } = large.nodes()[&node_id(n)].trajectory()
        else {
            panic!("node {n} walks");
        };
        let stream = crate::random::Stream::new(
            Seed::from(42),
            crate::random::Purpose::Mobility(node_id(n)),
        );
        assert_eq!(
            large.nodes()[&node_id(n)].track(),
            &crate::mobility::walk(*start, model, stream, Duration::from_secs(600))
                .expect("a walk"),
            "node {n}"
        );
    }
    // Another seed, other walks and places.
    let other = parse(&text(43)).expect("valid").into_default_run();
    assert_ne!(
        other.nodes()[&node_id(1)].track(),
        large.nodes()[&node_id(1)].track()
    );
    assert_ne!(
        other.nodes()[&node_id(2)].track(),
        large.nodes()[&node_id(2)].track()
    );
}

#[test]
fn a_walk_with_too_many_trips_cannot_run() {
    // 1 m² at 150 km/h without pauses for an hour: about 290 000 trips (ADR-104: at most 100 000).
    let crawl = "area = { min = [0.0, 0.0], max = [1.0, 1.0] }, speed_kmh = [150.0, 150.0], \
                 pause_s = [0.0, 0.0]";
    let hour = |text: String| text.replace("duration_s = 60", "duration_s = 3600");

    // A [[nodes]] walker: the scenario does not load, the problem at its trajectory.
    let text = hour(format!("{HEAD}{}", walker(9, crawl)));
    assert_eq!(errors(&text), [("too-many-trips", Some(6))]);

    // A group's walkers: the default run (no member: node 1 takes the one node) loads; a larger
    // run gives its first member's walk over the limit.
    let text = hour(format!(
        "{HEAD}node_count = 1\n{}[[groups]]\ncount = \"rest\"\n\
         placement = {{ kind = \"random\", {SQUARE_KM}, height_m = 1.5 }}\n\
         mobility = {{ kind = \"random_waypoint\", {crawl} }}\n",
        static_node(1, 0.0)
    ));
    let scenario = parse(&text).expect("valid at its default size");
    let error = scenario.run_of(node_count(3)).expect_err("too many trips");
    assert_eq!(error.kind(), "too-many-trips");
    assert!(
        matches!(error, SizeError::TooManyTrips { node, .. } if node == node_id(2)),
        "{error:?}"
    );

    // With a member in the default run, the scenario does not load, the problem at the group.
    let text = text.replace("node_count = 1", "node_count = 2");
    assert_eq!(
        errors(&text),
        [("too-many-trips", Some(8))],
        "at the [[groups]] header"
    );
}

/// Scenario texts with explicit nodes and groups, and a size.
fn scenarios() -> impl Strategy<Value = (String, BTreeSet<u8>, Vec<Option<u8>>, u8)> {
    (
        prop::collection::btree_set(1..=254_u8, 0..6),
        prop::collection::vec(prop::option::of(1..=5_u8), 1..4),
        1..=254_u8,
    )
        .prop_map(|(explicit, groups, size)| {
            let mut text = format!("{HEAD}node_count = {size}\n");
            for n in &explicit {
                text.push_str(&static_node(*n, f64::from(*n)));
            }
            for g in &groups {
                let count = g.map_or_else(|| "\"rest\"".to_owned(), |n| n.to_string());
                writeln!(
                    text,
                    "[[groups]]\ncount = {count}\nplacement = {{ kind = \"grid\", \
                     origin = [0.0, 0.0], spacing_m = 10.0, height_m = 1.0 }}"
                )
                .expect("writing to a String");
            }
            (text, explicit, groups, size)
        })
}

proptest! {
    #[test]
    fn a_run_has_its_size_keeps_the_explicit_ids_and_gives_each_group_its_share(
        (text, explicit, groups, size) in scenarios()
    ) {
        let fixed: usize = explicit.len() + groups.iter().flatten().map(|&n| usize::from(n)).sum::<usize>();
        let sharing = groups.iter().filter(|g| g.is_none()).count();
        let fits = usize::from(size) >= fixed && (sharing > 0 || usize::from(size) == fixed);
        match parse(&text) {
            Ok(scenario) => {
                prop_assert!(fits, "accepted a size that does not fit");
                let run = scenario.default_run();
                prop_assert_eq!(run.nodes().len(), usize::from(size));
                for n in &explicit {
                    prop_assert_eq!(run.nodes()[&node_id(*n)].origin(), &Origin::Node);
                }
                let mut members = vec![0_usize; groups.len()];
                for node in run.nodes().values() {
                    if let &Origin::Group { group, .. } = node.origin() {
                        members[group.get() - 1] += 1;
                    }
                }
                // Fixed groups get their count; the groups of the rest share it out: all of it,
                // evenly to within one member, earlier groups never fewer than later ones.
                let rest = usize::from(size) - fixed;
                let mut shares = Vec::new();
                for (g, &got) in groups.iter().zip(&members) {
                    match g {
                        Some(n) => prop_assert_eq!(got, usize::from(*n)),
                        None => shares.push(got),
                    }
                }
                prop_assert_eq!(shares.iter().sum::<usize>(), rest);
                if let (Some(most), Some(least)) = (shares.iter().max(), shares.iter().min()) {
                    prop_assert!(most - least <= 1, "{:?}", shares);
                }
                prop_assert!(shares.is_sorted_by(|a, b| a >= b), "{:?}", shares);
            }
            Err(ScenarioError::Invalid(problems)) => {
                prop_assert!(!fits, "refused a size that fits");
                prop_assert_eq!(problems.first().kind().kind(), "node-count-does-not-fit");
            }
            Err(ScenarioError::Toml(e)) => prop_assert!(false, "not a scenario: {e}"),
        }
    }
}

impl Scenario {
    /// The default run's asserts, in file order.
    #[must_use]
    pub(crate) fn asserts(&self) -> Vec<Assert> {
        self.default_run().asserts().to_vec()
    }
}

#[test]
fn every_image_config_error_kind_is_read_by_its_label_and_written_with_it() {
    assert_text_forms::<ImageConfigErrorKind>(&["image-config-missing", "image-config-unreadable"]);
}

#[rstest]
#[case::missing(|_: &Path| Ok(()), ImageConfigErrorKind::Missing)]
#[case::a_directory_where_the_file_goes(
    |dir: &Path| std::fs::create_dir(dir.join("defaults.toml")),
    ImageConfigErrorKind::Unreadable
)]
fn an_image_configuration_that_cannot_be_read_is_refused_with_its_kind(
    #[case] prepare: fn(&Path) -> io::Result<()>,
    #[case] expected: ImageConfigErrorKind,
) {
    let dir = tempfile::tempdir().expect("a directory");
    prepare(dir.path()).expect("prepared");
    let kind = ImageConfig::load(dir.path()).err().map(|e| e.kind());
    assert_eq!(kind, Some(expected));
}
