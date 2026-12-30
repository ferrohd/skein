// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison's plot as SVG (ADR-173), with plotters' SVG backend, as an assert's (ADR-135):
//! on the left each run's value by variant, the runs of a seed joined from the variant to each
//! baseline; on the right, against each baseline, each pair's statistic (that of the first
//! threshold, the ratio without one), the estimate and its interval, and the thresholds' bounds as
//! dashed lines; the legend beside them.

use std::collections::BTreeMap;
use std::ops::Range;

use plotters::prelude::*;
use skein_sim_model::comparison::{CompareJudgement, Estimate, NoData, Statistic, VariantName};
use skein_sim_model::ids::Seed;

use crate::output::report::DrawError;
use crate::output::report::svg::{
    Area, BOUNDS, Chart, Drawn, INFINITE, Key, SAMPLES, SIZE, Swatch, draw_legend, range,
};

/// The width of the panel of the runs' values; the statistic's takes as much, the legend the rest.
const PANEL_WIDTH: u32 = 380;
/// The lines that join a seed's runs.
const PAIRED: RGBColor = RGBColor(150, 150, 150);
/// The estimate and its interval.
const ESTIMATE: RGBColor = BLACK;

/// `judgement`'s plot as an SVG document, with its runs' `values`, each variant's by seed.
///
/// # Errors
/// [`DrawError`] if plotters cannot draw it.
pub(super) fn svg(
    judgement: &CompareJudgement<'_>,
    values: &BTreeMap<&VariantName, BTreeMap<Seed, Option<f64>>>,
) -> Result<String, DrawError> {
    let mut text = String::new();
    {
        let root = SVGBackend::with_string(&mut text, SIZE).into_drawing_area();
        root.fill(&WHITE)?;
        let (runs, rest) = root.split_horizontally(PANEL_WIDTH);
        let (statistic, legend) = rest.split_horizontally(PANEL_WIDTH);
        let mut keys = draw_runs(&runs, judgement, values)?;
        keys.extend(draw_statistic(&statistic, judgement)?);
        draw_legend(&legend, &keys)?;
        root.present()?;
    }
    Ok(text)
}

/// `n` as a coordinate: a column's place on a categorical axis.
fn column(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

/// An axis of `columns` columns, one around each of 0, 1, …
fn columns(columns: usize) -> Range<f64> {
    -0.5..(column(columns) - 0.5)
}

/// The label of the column at `x` among `names`: its name at the column's place, none between.
fn column_label(names: &[String], x: f64) -> String {
    names
        .iter()
        .enumerate()
        .find(|&(i, _)| (column(i) - x).abs() < 1e-9)
        .map_or_else(String::new, |(_, name)| name.clone())
}

/// Each run's value by variant, the variant's first, and each seed's runs joined from the
/// variant to each baseline; infinite values at the top edge.
fn draw_runs(
    area: &Area<'_>,
    judgement: &CompareJudgement<'_>,
    values: &BTreeMap<&VariantName, BTreeMap<Seed, Option<f64>>>,
) -> Drawn<Vec<Key>> {
    let compare = judgement.compare;
    let variants: Vec<&VariantName> = std::iter::once(compare.variant())
        .chain(compare.baselines().iter())
        .collect();
    let none = BTreeMap::new();
    let runs = |variant: &VariantName| values.get(variant).unwrap_or(&none);
    let names: Vec<String> = variants.iter().map(ToString::to_string).collect();
    let x = columns(variants.len());
    let y = range(
        variants
            .iter()
            .flat_map(|&variant| runs(variant).values().copied().flatten()),
    );
    let mut chart = ChartBuilder::on(area)
        .caption(
            format!("{}: each run's {}", compare.name(), compare.aggregation()),
            ("sans-serif", 16),
        )
        .margin(10)
        .x_label_area_size(40)
        .y_label_area_size(60)
        .build_cartesian_2d(x.clone(), y.clone())?;
    let metric: &'static str = compare.metric().kind().into();
    chart
        .configure_mesh()
        .disable_x_mesh()
        .x_labels(variants.len())
        .x_label_formatter(&|x| column_label(&names, *x))
        .y_desc(metric)
        .draw()?;
    let at = |value: f64| if value.is_finite() { value } else { y.end };
    let mut paired = false;
    for (b, &baseline) in variants.iter().enumerate().skip(1) {
        for (seed, &value) in runs(compare.variant()) {
            if let (Some(a), Some(Some(b_value))) = (value, runs(baseline).get(seed)) {
                paired = true;
                chart.draw_series(std::iter::once(PathElement::new(
                    [(0.0, at(a)), (column(b), at(*b_value))],
                    PAIRED.stroke_width(1),
                )))?;
            }
        }
    }
    let mut infinite = false;
    for (i, &variant) in variants.iter().enumerate() {
        for value in runs(variant).values().copied().flatten() {
            if value.is_finite() {
                chart.draw_series(std::iter::once(Circle::new(
                    (column(i), value),
                    3,
                    SAMPLES.filled(),
                )))?;
            } else {
                infinite = true;
                chart.draw_series(std::iter::once(TriangleMarker::new(
                    (column(i), y.end),
                    5,
                    INFINITE.filled(),
                )))?;
            }
        }
    }
    let mut keys = vec![(
        Swatch::Dot(SAMPLES.to_rgba()),
        "each run's value".to_owned(),
    )];
    if paired {
        keys.push((
            Swatch::Line(PAIRED.to_rgba(), 1),
            "a seed's runs".to_owned(),
        ));
    }
    if infinite {
        keys.push((
            Swatch::Triangle(INFINITE.to_rgba()),
            "infinite (top edge)".to_owned(),
        ));
    }
    Ok(keys)
}

/// Against each baseline, each pair's statistic, the estimate and its interval, with the bounds of
/// the thresholds on it.
fn draw_statistic(area: &Area<'_>, judgement: &CompareJudgement<'_>) -> Drawn<Vec<Key>> {
    let compare = judgement.compare;
    let statistic = compare
        .thresholds()
        .first()
        .map_or(Statistic::Ratio, |bound| bound.statistic());
    let bounds: Vec<_> = compare
        .thresholds()
        .iter()
        .filter(|bound| bound.statistic() == statistic)
        .collect();
    let names: Vec<String> = judgement
        .against
        .iter()
        .map(|against| format!("against {}", against.baseline))
        .collect();
    let x = columns(judgement.against.len());
    // Each baseline's pairs' values of the statistic, those undefined left out, and its estimate.
    let against: Vec<(Vec<f64>, &Result<Estimate, NoData>)> = judgement
        .against
        .iter()
        .map(|against| {
            let values = against
                .pairs
                .iter()
                .filter_map(|pair| pair.statistic(statistic))
                .filter(|value| !value.is_nan())
                .collect();
            (values, against.estimate(statistic))
        })
        .collect();
    let y = range(
        against
            .iter()
            .flat_map(|(values, estimate)| {
                let estimate = estimate.as_ref().ok();
                let ends = estimate
                    .and_then(|e| e.interval)
                    .map(|i| [i.low, i.high])
                    .into_iter()
                    .flatten();
                values
                    .iter()
                    .copied()
                    .chain(estimate.map(|e| e.point))
                    .chain(ends)
            })
            .chain(bounds.iter().map(|bound| bound.bound())),
    );
    let mut chart = ChartBuilder::on(area)
        .caption(format!("each pair's {statistic}"), ("sans-serif", 16))
        .margin(10)
        .x_label_area_size(40)
        .y_label_area_size(60)
        .build_cartesian_2d(x.clone(), y.clone())?;
    chart
        .configure_mesh()
        .disable_x_mesh()
        .x_labels(judgement.against.len())
        .x_label_formatter(&|x| column_label(&names, *x))
        .y_desc(statistic.to_string())
        .draw()?;
    for (i, (values, estimate)) in against.iter().enumerate() {
        draw_against(&mut chart, column(i), values, estimate.as_ref().ok(), &y)?;
    }
    let mut keys = vec![(
        Swatch::Dot(SAMPLES.to_rgba()),
        format!("each pair's {statistic}"),
    )];
    if against.iter().any(|(_, estimate)| estimate.is_ok()) {
        keys.push((
            Swatch::Line(ESTIMATE.to_rgba(), 2),
            "estimate and interval".to_owned(),
        ));
    }
    for bound in bounds {
        chart.draw_series(DashedLineSeries::new(
            [(x.start, bound.bound()), (x.end, bound.bound())],
            6,
            4,
            BOUNDS.stroke_width(2),
        ))?;
        keys.push((Swatch::Dashed(BOUNDS.to_rgba()), format!("bound: {bound}")));
    }
    Ok(keys)
}

/// A baseline's pairs' `values` of the statistic in the column at `c`, beside them its `estimate`
/// and its interval; a value beyond the axis `y` at its edge.
fn draw_against(
    chart: &mut Chart<'_, '_>,
    c: f64,
    values: &[f64],
    estimate: Option<&Estimate>,
    y: &Range<f64>,
) -> Drawn<()> {
    let at = |value: f64| value.clamp(y.start, y.end);
    for &value in values {
        if value.is_finite() {
            chart.draw_series(std::iter::once(Circle::new(
                (c, value),
                3,
                SAMPLES.filled(),
            )))?;
        } else {
            chart.draw_series(std::iter::once(TriangleMarker::new(
                (c, at(value)),
                5,
                INFINITE.filled(),
            )))?;
        }
    }
    let Some(estimate) = estimate else {
        return Ok(());
    };
    if let Some(interval) = estimate.interval {
        chart.draw_series(std::iter::once(PathElement::new(
            [(c + 0.15, at(interval.low)), (c + 0.15, at(interval.high))],
            ESTIMATE.stroke_width(2),
        )))?;
    }
    if !estimate.point.is_nan() {
        chart.draw_series(std::iter::once(PathElement::new(
            [
                (c + 0.05, at(estimate.point)),
                (c + 0.25, at(estimate.point)),
            ],
            ESTIMATE.stroke_width(3),
        )))?;
    }
    Ok(())
}
