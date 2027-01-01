// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An assert's plot as SVG (ADR-135), with plotters' SVG backend: the data
//! [`skein_sim_model::plot`] gives, its thresholds' bounds as dashed lines, and on a time axis
//! the run's events as vertical lines, bold those the assert follows; the legend beside the chart,
//! where it hides nothing (plotters' own is drawn over the data).

use std::io;
use std::ops::Range;

use plotters::coord::Shift;
use plotters::coord::types::RangedCoordf64;
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};
use skein_sim_model::plot::{Bucket, Distribution, Follow, Marks, Plot, Timeline, View};
use thiserror::Error;

/// A plot's width and height, in pixels. Presentation only (ADR-135).
pub(in crate::output) const SIZE: (u32, u32) = (1000, 400);
/// The width of the chart; the legend takes the rest.
pub(in crate::output) const CHART_WIDTH: u32 = 760;
/// The samples, their buckets' medians and their shares.
pub(in crate::output) const SAMPLES: RGBColor = BLUE;
/// The thresholds' bounds.
pub(in crate::output) const BOUNDS: RGBColor = RED;
/// The infinite samples.
pub(in crate::output) const INFINITE: RGBColor = MAGENTA;
/// The events the samples do not follow: orange, apart from the grey grid.
const EVENTS: RGBColor = RGBColor(230, 140, 0);
/// The events they follow.
const FOLLOWED: RGBColor = BLACK;

/// Why a plot cannot be drawn.
#[derive(Debug, Error)]
#[error("cannot draw the plot")]
pub struct DrawError(#[source] pub(in crate::output) DrawingAreaErrorKind<io::Error>);

impl From<DrawingAreaErrorKind<io::Error>> for DrawError {
    fn from(error: DrawingAreaErrorKind<io::Error>) -> Self {
        Self(error)
    }
}

/// `plot` as an SVG document, titled `title`, of samples of `metric`.
///
/// # Errors
/// [`DrawError`] if plotters cannot draw it.
pub(super) fn svg(plot: &Plot, title: &str, metric: &str) -> Result<String, DrawError> {
    let mut text = String::new();
    {
        let root = SVGBackend::with_string(&mut text, SIZE).into_drawing_area();
        root.fill(&WHITE)?;
        let (chart, legend) = root.split_horizontally(CHART_WIDTH);
        let keys = match plot.view() {
            View::Timeline(timeline) => draw_timeline(&chart, plot, timeline, title, metric)?,
            View::Distribution(distribution) => {
                draw_distribution(&chart, plot, distribution, title, metric)?
            }
        };
        draw_legend(&legend, &keys)?;
        root.present()?;
    }
    Ok(text)
}

pub(in crate::output) type Area<'a> = DrawingArea<SVGBackend<'a>, Shift>;
pub(in crate::output) type Drawn<T> = Result<T, DrawingAreaErrorKind<io::Error>>;

/// What a legend's entry shows beside its label.
#[derive(Debug, Clone, Copy)]
pub(in crate::output) enum Swatch {
    /// A line of a colour and width.
    Line(RGBAColor, u32),
    /// A dashed line.
    Dashed(RGBAColor),
    /// A dot.
    Dot(RGBAColor),
    /// A filled band.
    Band(RGBAColor),
    /// A triangle.
    Triangle(RGBAColor),
}

/// A legend's entry: what it shows, and its label.
pub(in crate::output) type Key = (Swatch, String);

fn draw_timeline(
    area: &Area<'_>,
    plot: &Plot,
    line: &Timeline,
    title: &str,
    metric: &str,
) -> Drawn<Vec<Key>> {
    let x = range([line.start().as_secs_f64(), line.end().as_secs_f64()].into_iter());
    let bounds = plot.bounds().iter().map(|threshold| threshold.bound());
    let y = match line.marks() {
        Marks::Points(points) => range(points.iter().map(|&(_, value)| value.get()).chain(bounds)),
        Marks::Envelope(buckets) => range(
            buckets
                .iter()
                .flat_map(|bucket| [bucket.min().get(), bucket.max().get()])
                .chain(bounds),
        ),
        Marks::Shares(_) => range([0.0, 1.0].into_iter().chain(bounds)),
    };
    let y_label = match line.marks() {
        Marks::Points(_) | Marks::Envelope(_) => metric.to_owned(),
        Marks::Shares(_) => format!("{metric}: share of yes"),
    };
    let mut chart = ChartBuilder::on(area)
        .caption(title, ("sans-serif", 18))
        .margin(10)
        .x_label_area_size(40)
        .y_label_area_size(60)
        .build_cartesian_2d(x.clone(), y.clone())?;
    chart
        .configure_mesh()
        .x_desc("t (s)")
        .y_desc(y_label)
        .draw()?;
    let mut keys = draw_events(&mut chart, line, &y)?;
    keys.extend(draw_marks(&mut chart, line.marks())?);
    if !line.infinite().is_empty() {
        chart.draw_series(
            line.infinite()
                .iter()
                .map(|t| TriangleMarker::new((t.as_secs_f64(), y.end), 5, INFINITE.filled())),
        )?;
        keys.push((
            Swatch::Triangle(INFINITE.to_rgba()),
            "infinite (top edge)".to_owned(),
        ));
    }
    for threshold in plot.bounds() {
        let bound = threshold.bound();
        chart.draw_series(DashedLineSeries::new(
            [(x.start, bound), (x.end, bound)],
            6,
            4,
            BOUNDS.stroke_width(2),
        ))?;
        keys.push((
            Swatch::Dashed(BOUNDS.to_rgba()),
            format!("bound: {threshold}"),
        ));
    }
    Ok(keys)
}

pub(in crate::output) type Chart<'a, 'b> =
    ChartContext<'a, SVGBackend<'b>, Cartesian2d<RangedCoordf64, RangedCoordf64>>;

/// `line`'s events, each a vertical line across `y`, with their legend: the kind its samples
/// follow, if one of its events is of it, and the others.
fn draw_events(chart: &mut Chart<'_, '_>, line: &Timeline, y: &Range<f64>) -> Drawn<Vec<Key>> {
    let (mut followed, mut other) = (false, false);
    for event in line.events() {
        let t = event.at.as_secs_f64();
        let (color, width) = match line.follow(event) {
            Follow::Followed => {
                followed = true;
                (FOLLOWED, 2)
            }
            Follow::Other => {
                other = true;
                (EVENTS, 1)
            }
        };
        chart.draw_series(std::iter::once(PathElement::new(
            [(t, y.start), (t, y.end)],
            color.stroke_width(width),
        )))?;
    }
    let mut keys = Vec::new();
    if followed && let Some(kind) = line.follows() {
        keys.push((
            Swatch::Line(FOLLOWED.to_rgba(), 2),
            format!("{kind} (followed)"),
        ));
    }
    if other {
        keys.push((Swatch::Line(EVENTS.to_rgba(), 1), "other events".to_owned()));
    }
    Ok(keys)
}

/// A timeline's samples, with their legend.
fn draw_marks(chart: &mut Chart<'_, '_>, marks: &Marks) -> Drawn<Vec<Key>> {
    match marks {
        Marks::Points(points) => {
            chart.draw_series(points.iter().map(|&(t, value)| {
                Circle::new((t.as_secs_f64(), value.get()), 2, SAMPLES.filled())
            }))?;
            Ok(vec![(
                Swatch::Dot(SAMPLES.to_rgba()),
                "each sample".to_owned(),
            )])
        }
        Marks::Envelope(buckets) => {
            let band = SAMPLES.mix(0.25);
            chart.draw_series(buckets.iter().map(|bucket| {
                Rectangle::new(
                    [
                        (bucket.bucket().start().as_secs_f64(), bucket.min().get()),
                        (bucket.bucket().end().as_secs_f64(), bucket.max().get()),
                    ],
                    band.filled(),
                )
            }))?;
            // A line through each run of buckets in a row, none across buckets without samples: a
            // reroute's silence is no ramp.
            for run in
                buckets.chunk_by(|before, after| before.bucket().end() == after.bucket().start())
            {
                chart.draw_series(LineSeries::new(
                    run.iter()
                        .map(|bucket| (middle(bucket.bucket()), bucket.median().get())),
                    SAMPLES.stroke_width(1),
                ))?;
            }
            Ok(vec![
                (Swatch::Band(band), "bucket's min to max".to_owned()),
                (
                    Swatch::Line(SAMPLES.to_rgba(), 1),
                    "bucket's median".to_owned(),
                ),
            ])
        }
        Marks::Shares(shares) => {
            chart.draw_series(shares.iter().map(|share| {
                PathElement::new(
                    [
                        (share.bucket.start().as_secs_f64(), share.yes.get()),
                        (share.bucket.end().as_secs_f64(), share.yes.get()),
                    ],
                    SAMPLES.stroke_width(2),
                )
            }))?;
            chart.draw_series(shares.iter().map(|share| {
                Circle::new((middle(share.bucket), share.yes.get()), 2, SAMPLES.filled())
            }))?;
            Ok(vec![(
                Swatch::Dot(SAMPLES.to_rgba()),
                "bucket's share of yes".to_owned(),
            )])
        }
    }
}

fn draw_distribution(
    area: &Area<'_>,
    plot: &Plot,
    distribution: &Distribution,
    title: &str,
    metric: &str,
) -> Drawn<Vec<Key>> {
    let bounds = plot.bounds().iter().map(|threshold| threshold.bound());
    let x = range(
        distribution
            .steps()
            .iter()
            .map(|step| step.value.get())
            .chain(bounds),
    );
    let y = range([0.0, 1.0].into_iter());
    let mut chart = ChartBuilder::on(area)
        .caption(title, ("sans-serif", 18))
        .margin(10)
        .x_label_area_size(40)
        .y_label_area_size(60)
        .build_cartesian_2d(x.clone(), y.clone())?;
    chart
        .configure_mesh()
        .x_desc(metric)
        .y_desc("share of the samples at most")
        .draw()?;
    // Flat from the axis's start, each step rising at its value from the share before it, then
    // flat to the axis's end.
    let mut steps = vec![(x.start, 0.0)];
    let mut below = 0.0;
    for step in distribution.steps() {
        let share = step.at_most.get();
        let value = step.value.get();
        steps.extend([(value, below), (value, share)]);
        below = share;
    }
    steps.push((x.end, below));
    chart.draw_series(LineSeries::new(steps, SAMPLES.stroke_width(2)))?;
    let label = match distribution.infinite() {
        0 => "share at most each value".to_owned(),
        n => format!("share at most each value ({n} infinite)"),
    };
    let mut keys = vec![(Swatch::Line(SAMPLES.to_rgba(), 2), label)];
    for threshold in plot.bounds() {
        let bound = threshold.bound();
        chart.draw_series(DashedLineSeries::new(
            [(bound, y.start), (bound, y.end)],
            6,
            4,
            BOUNDS.stroke_width(2),
        ))?;
        keys.push((
            Swatch::Dashed(BOUNDS.to_rgba()),
            format!("bound: {threshold}"),
        ));
    }
    Ok(keys)
}

/// `keys`, one a line from the top of `area`.
pub(in crate::output) fn draw_legend(area: &Area<'_>, keys: &[Key]) -> Drawn<()> {
    let label = TextStyle::from(("sans-serif", 13).into_font())
        .color(&BLACK)
        .pos(Pos::new(HPos::Left, VPos::Center));
    for (y, (swatch, text)) in (48_i32..).step_by(22).zip(keys) {
        match *swatch {
            Swatch::Line(color, width) => {
                area.draw(&PathElement::new(
                    [(8, y), (32, y)],
                    color.stroke_width(width),
                ))?;
            }
            Swatch::Dashed(color) => {
                for (start, end) in [(8, 15), (19, 26), (30, 32)] {
                    area.draw(&PathElement::new(
                        [(start, y), (end, y)],
                        color.stroke_width(2),
                    ))?;
                }
            }
            Swatch::Dot(color) => area.draw(&Circle::new((20, y), 3, color.filled()))?,
            Swatch::Band(color) => area.draw(&Rectangle::new(
                [(8, y.saturating_sub(5)), (32, y.saturating_add(5))],
                color.filled(),
            ))?,
            Swatch::Triangle(color) => {
                area.draw(&TriangleMarker::new((20, y), 5, color.filled()))?;
            }
        }
        area.draw(&Text::new(text.as_str(), (40, y), label.clone()))?;
    }
    Ok(())
}

/// A bucket's middle, in seconds.
const fn middle(bucket: Bucket) -> f64 {
    f64::midpoint(bucket.start().as_secs_f64(), bucket.end().as_secs_f64())
}

/// An axis that holds `values`, with a margin of 5 % of their spread on each side; one around a
/// single value; 0 to 1 without any.
pub(in crate::output) fn range(values: impl Iterator<Item = f64>) -> Range<f64> {
    let (low, high) = values
        .filter(|value| value.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        });
    if low > high {
        return 0.0..1.0;
    }
    let spread = high - low;
    let margin = if spread > 0.0 {
        spread * 0.05
    } else {
        (high.abs() * 0.1).max(1.0)
    };
    (low - margin)..(high + margin)
}

#[cfg(test)]
mod tests;
