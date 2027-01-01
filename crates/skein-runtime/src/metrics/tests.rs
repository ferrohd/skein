// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::prelude::*;
use rstest::rstest;
use skein_common::name::{TextForm, UnknownName};

use super::*;
use crate::testing::{BusGone, BusGoneKind};
use crate::{TaskCause, TaskEnd, TaskEndKind, TaskName};

/// A test daemon's outcomes.
#[derive(strum::Display, strum::EnumString, strum::IntoStaticStr, strum::VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Outcome {
    #[strum(to_string = "settled")]
    Settled,
    #[strum(to_string = "acted")]
    Acted,
}

impl TextForm for Outcome {
    const WHAT: &'static str = "outcome";
}

const PLANS: MetricName = MetricName::new("plans");
const BANDS: MetricName = MetricName::new("bands");
const TASK_ENDS: MetricName = MetricName::new("task_ends");

/// A daemon's metrics: plans by outcome, bands by outcome, task ends by kind.
fn metrics() -> (
    Metrics,
    KindCounter<Outcome>,
    KindGauge<Outcome>,
    KindCounter<TaskEndKind>,
) {
    let mut builder = MetricsBuilder::new(Service::Radiod);
    let plans = builder.counter_by_kind(PLANS, Help::new("The plans made, by outcome"));
    let bands = builder.gauge_by_kind(BANDS, Help::new("The bands, by their last outcome"));
    let ends = builder.counter_by_kind(TASK_ENDS, Help::new("The tasks' ends, by kind"));
    (builder.build(), plans, bands, ends)
}

/// `text` with each family's series sorted: prometheus-client writes them in its hash map's order,
/// which changes from run to run and means nothing to a reader of the page.
fn sorted_series(text: &str) -> String {
    let mut sorted = Vec::new();
    let mut series = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') {
            series.sort_unstable();
            sorted.append(&mut series);
            sorted.push(line);
        } else {
            series.push(line);
        }
    }
    series.sort_unstable();
    sorted.append(&mut series);
    sorted.join("\n") + "\n"
}

#[test]
fn the_metrics_page_lists_every_kind_at_zero() {
    let (metrics, _plans, _bands, _ends) = metrics();
    insta::assert_snapshot!(sorted_series(&metrics.text().expect("the text")));
}

#[test]
fn counters_and_gauges_count_by_kind() {
    let (metrics, plans, bands, ends) = metrics();
    plans.inc(Outcome::Acted);
    plans.inc(Outcome::Acted);
    bands.set(Outcome::Settled, 2);
    ends.inc(
        TaskEnd::Aborted {
            task: TaskName::new("reader"),
        }
        .kind(),
    );
    let text = metrics.text().expect("the text");
    for line in [
        "skein_radiod_plans_total{kind=\"acted\"} 2",
        "skein_radiod_plans_total{kind=\"settled\"} 0",
        "skein_radiod_bands{kind=\"settled\"} 2",
        "skein_radiod_task_ends_total{kind=\"task-aborted\"} 1",
        "skein_radiod_task_ends_total{kind=\"task-failed\"} 0",
    ] {
        assert!(text.lines().any(|l| l == line), "{line} in:\n{text}");
    }
}

/// `READER`'s end: it failed with a [`BusGone`].
fn readers_failure() -> TaskEnd {
    TaskEnd::Failed {
        task: TaskName::new("reader"),
        cause: TaskCause::of(BusGoneKind::BusGone),
        error: std::sync::Arc::new(BusGone),
    }
}

#[test]
fn task_ends_are_counted_by_kind_and_a_failures_cause() {
    let mut builder = MetricsBuilder::new(Service::Radiod);
    let ends = builder
        .task_end_counter(TASK_ENDS, Help::new("The tasks' ends, by kind and cause"))
        .with_causes::<BusGoneKind>();
    let metrics = builder.build();
    let text = metrics.text().expect("the text");
    let zero = sorted_series(&text);
    insta::assert_snapshot!(zero);
    ends.inc(&readers_failure());
    ends.inc(&readers_failure());
    ends.inc(&TaskEnd::Aborted {
        task: TaskName::new("reader"),
    });
    let text = metrics.text().expect("the text");
    for line in [
        "skein_radiod_task_ends_total{kind=\"task-failed\",cause=\"bus-gone\"} 2",
        "skein_radiod_task_ends_total{kind=\"task-aborted\",cause=\"\"} 1",
        "skein_radiod_task_ends_total{kind=\"task-returned\",cause=\"\"} 0",
    ] {
        assert!(text.lines().any(|l| l == line), "{line} in:\n{text}");
    }
}

#[test]
#[should_panic(expected = "the metric plans is registered twice")]
fn a_name_registered_twice_panics() {
    let mut builder = MetricsBuilder::new(Service::Radiod);
    let _counter = builder.counter_by_kind::<Outcome>(PLANS, Help::new("The plans"));
    let _gauge = builder.gauge_by_kind::<Outcome>(PLANS, Help::new("The plans again"));
}

#[rstest]
#[case::a_word("plans")]
#[case::words_and_digits("band2_state")]
#[case::total_inside("totals_seen")]
fn a_metric_name_is_accepted(#[case] name: &str) {
    assert!(is_metric_name(name.as_bytes()));
}

#[rstest]
#[case::empty("")]
#[case::uppercase("Plans")]
#[case::a_leading_digit("2plans")]
#[case::a_leading_underscore("_plans")]
#[case::a_dash("band-state")]
#[case::the_prefix_again("skein_plans")]
#[case::a_counters_suffix("plans_total")]
fn a_text_that_is_no_metric_name_is_refused(#[case] name: &str) {
    assert!(!is_metric_name(name.as_bytes()));
}

#[rstest]
#[case::a_sentence("The plans made, by outcome")]
#[case::one_word("Plans")]
fn a_help_is_accepted(#[case] text: &str) {
    assert!(is_help(text.as_bytes()));
}

#[rstest]
#[case::empty("")]
#[case::a_final_period("The plans made.")]
#[case::two_lines("The plans\nmade")]
#[case::a_backslash("The plans \\ made")]
#[case::a_quote("The \"plans\"")]
fn a_text_that_is_no_help_is_refused(#[case] text: &str) {
    assert!(!is_help(text.as_bytes()));
}

proptest! {
    /// A metric name is exactly a lowercase letter, then lowercase letters, digits and `_`, without
    /// the prefix or a counter's suffix.
    #[test]
    fn a_metric_name_is_exactly_the_lowercase_words_prometheus_client_writes(
        name in prop_oneof![
            "[a-z][a-z0-9_]{0,15}",
            "skein_[a-z0-9_]{0,8}",
            "[a-z][a-z0-9_]{0,8}_total",
            "[ -~]{0,16}",
        ]
    ) {
        let expected = name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            && !name.starts_with("skein_")
            && !name.ends_with("_total");
        prop_assert_eq!(is_metric_name(name.as_bytes()), expected, "{:?}", name);
    }

    /// A help is exactly a non-empty line without `\`, `"` or a final `.`.
    #[test]
    fn a_help_is_exactly_one_line_without_escapes_or_a_final_period(text in "[ -~\n]{0,16}") {
        let expected = !text.is_empty()
            && !text.contains(['\n', '\\', '"'])
            && !text.ends_with('.');
        prop_assert_eq!(is_help(text.as_bytes()), expected, "{:?}", text);
    }
}
