// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reading a comparison file (ADR-173): the TOML parser, each variant's scenario loaded, then
//! each `[[compare]]` table checked against the variants it names. Every problem is reported at its
//! place, in the file's order: `path:line:column: message`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use skein_common::error::ErrorChain;
use skein_common::non_empty::{NonEmpty, both};
use thiserror::Error;

use super::{Compare, CompareName, Comparisons, Taken, Variant, VariantName, raw};
use crate::scenario::{
    Aggregation, AssertProblem, FlowWindow, LoadError, MetricKind, Names, NatureKind, Scenario,
    ScenarioName, Selection, line_column,
};
use crate::verdict::{self, Misfit};

impl Comparisons {
    /// Reads and checks the comparison file at `path`, and the scenario files its variants name
    /// (with their route files), each resolved against the comparison file's directory unless it
    /// is absolute.
    ///
    /// # Errors
    /// [`ComparisonsLoadError`] when the file cannot be read or is not a valid comparison file; a
    /// variant's scenario that cannot be loaded makes it invalid.
    pub fn load(path: &Path) -> Result<Self, ComparisonsLoadError> {
        let text = fs::read_to_string(path).map_err(|source| ComparisonsLoadError::Read {
            path: path.to_owned(),
            source,
        })?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        Self::parse(&text, dir, &mut |file| fs::read_to_string(file))
            .map_err(|error| ComparisonsLoadError::invalid(path, text, error))
    }

    /// Checks the comparison `text`, for tests (feature `test-util`): as [`Self::load`] checks a
    /// file's, as if the file were `comparison.toml`, its scenario files those of `files` by their
    /// paths.
    ///
    /// # Errors
    /// [`ComparisonsLoadError::Invalid`] when the text is not a valid comparison file.
    #[cfg(any(test, feature = "test-util"))]
    pub fn from_text(text: &str, files: &[(&str, &str)]) -> Result<Self, ComparisonsLoadError> {
        let files: BTreeMap<PathBuf, &str> = files
            .iter()
            .map(|&(path, text)| (PathBuf::from(path), text))
            .collect();
        Self::parse(text, Path::new(""), &mut |file| {
            files
                .get(file)
                .map(|&text| text.to_owned())
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, file.display().to_string()))
        })
        .map_err(|error| {
            ComparisonsLoadError::invalid(Path::new("comparison.toml"), text.to_owned(), error)
        })
    }

    /// Checks a comparison file's text. Its scenario files, and theirs, are resolved against `dir`,
    /// the file's directory, and read with `read`.
    ///
    /// # Errors
    /// [`ComparisonsError`] when the text is not a valid comparison file.
    fn parse(
        text: &str,
        dir: &Path,
        read: &mut impl FnMut(&Path) -> io::Result<String>,
    ) -> Result<Self, ComparisonsError> {
        let raw: raw::Comparisons = toml::from_str(text).map_err(ComparisonsError::Toml)?;
        let declared: BTreeSet<VariantName> = raw.variants.keys().cloned().collect();
        let (variants, unloaded) = variants(raw.variants, dir, read);
        let mut used = BTreeSet::new();
        let mut names = Names::new();
        let mut compares = Vec::new();
        let mut problems = Vec::new();
        for (position, raw) in (1..).zip(raw.compares) {
            let span = raw.span();
            let (given, selection, table) = raw.into_inner().split();
            let default = || CompareName::default_for(selection.metric, position);
            let name = names
                .name(given, default)
                .map_err(|name| NonEmpty::new(ComparisonProblem::NameTaken(name)));
            let baselines = baselines(&table, &declared);
            let known = if declared.contains(&table.variant) {
                Ok(())
            } else {
                Err(NonEmpty::new(ComparisonProblem::NotAVariant(
                    table.variant.clone(),
                )))
            };
            used.insert(table.variant.clone());
            used.extend(table.baselines.iter().cloned());
            let taken = match selection.metric {
                MetricKind::Trend(kind) => {
                    taken(kind, &selection, &table, &variants).map(|taken| {
                        taken.map(|(metric, aggregation, window)| {
                            (
                                Taken::Trend {
                                    metric,
                                    aggregation,
                                },
                                window,
                            )
                        })
                    })
                }
                MetricKind::Rate(kind) => taken(kind, &selection, &table, &variants).map(|taken| {
                    taken.map(|(metric, aggregation, window)| {
                        (
                            Taken::Rate {
                                metric,
                                aggregation,
                            },
                            window,
                        )
                    })
                }),
            };
            match both(both(both(name, baselines), known), taken) {
                Ok((((name, baselines), ()), Some((taken, window)))) => {
                    compares.push(Compare {
                        name,
                        taken,
                        window,
                        variant: table.variant,
                        baselines,
                        thresholds: table.thresholds,
                    });
                }
                // Every variant it names is declared and none loaded: their problems are at their
                // declarations.
                Ok((_, None)) => {}
                Err(found) => problems.extend(
                    found
                        .into_iter()
                        .map(|kind| Problem::at(span.clone(), kind)),
                ),
            }
        }
        let checked = NonEmpty::try_from_vec(problems).map_or(Ok(compares), Err);
        let unused: Vec<Problem> = variants
            .spans
            .iter()
            .filter(|(name, _)| !used.contains(*name))
            .map(|(name, span)| Problem::at(span.clone(), ComparisonProblem::Unused(name.clone())))
            .collect();
        let unused = NonEmpty::try_from_vec(unused).map_or(Ok(()), Err);
        let (((), compares), ()) = both(both(unloaded, checked), unused)
            .map_err(|problems| ComparisonsError::Invalid(in_file_order(problems)))?;
        let compares = NonEmpty::try_from_vec(compares).map_err(|_none| {
            ComparisonsError::Invalid(NonEmpty::new(Problem {
                span: None,
                kind: ComparisonProblem::NoCompares,
            }))
        })?;
        Ok(Self {
            name: raw.name,
            variants: variants.loaded,
            compares,
        })
    }
}

/// What `table` takes of its metric, of `kind`, as `selection` selects it, and when: its
/// aggregation, fitted to the kind's nature, and the selection checked against each variant it
/// names that loaded. The first one's selection is the comparison's, the same in every variant that
/// fits it; none without such a variant.
///
/// # Errors
/// An aggregation that does not apply to the metric's samples, reported before the selection's
/// problems, then those, in the variants' order.
fn taken<K: NatureKind>(
    kind: K,
    selection: &Selection,
    table: &raw::Compared,
    variants: &Variants,
) -> Result<Option<TakenOf<K>>, NonEmpty<ComparisonProblem>> {
    let fit = K::Aggregation::try_from(table.aggregation).map_err(|aggregation| {
        NonEmpty::new(ComparisonProblem::NotForSamples {
            metric: kind.into(),
            aggregation,
        })
    });
    let mut selected = Ok(None);
    let of_table = std::iter::once(&table.variant).chain(&table.baselines);
    for (variant, loaded) in of_table.filter_map(|v| variants.get(v).map(|l| (v, l))) {
        let checked = loaded.scenario.select(kind, selection).map_err(|problems| {
            problems.mapped(|source| ComparisonProblem::Selection {
                variant: variant.clone(),
                source,
            })
        });
        selected = both(selected, checked).map(|(first, this)| first.or(Some(this)));
    }
    both(fit, selected).map(|(aggregation, selected)| {
        selected.map(|(metric, window)| (metric, aggregation, window))
    })
}

/// A comparison's metric of a kind `K`, the aggregation it takes, one of its nature's, and when.
type TakenOf<K> = (
    <K as NatureKind>::Metric,
    <K as NatureKind>::Aggregation,
    FlowWindow,
);

/// The variants that loaded, by name, and where each was declared.
struct Variants {
    loaded: BTreeMap<VariantName, Variant>,
    spans: BTreeMap<VariantName, Range<usize>>,
}

impl Variants {
    fn get(&self, name: &VariantName) -> Option<&Variant> {
        self.loaded.get(name)
    }
}

/// Each variant of `raw` with its scenario loaded: resolved against `dir` and read with `read`, as
/// its route files are against the scenario's directory. A scenario that cannot be loaded, one that
/// an earlier variant has (their runs could not be told apart), and one whose runs do not fit the
/// first variant's (nodes and flows) are problems, one for each variant left out.
fn variants(
    raw: BTreeMap<VariantName, toml::Spanned<raw::Variant>>,
    dir: &Path,
    read: &mut impl FnMut(&Path) -> io::Result<String>,
) -> (Variants, Result<(), NonEmpty<Problem>>) {
    let mut loaded: BTreeMap<VariantName, Variant> = BTreeMap::new();
    let mut spans = BTreeMap::new();
    let mut problems = Vec::new();
    let mut scenarios: BTreeMap<ScenarioName, VariantName> = BTreeMap::new();
    for (name, raw) in raw {
        let span = raw.span();
        spans.insert(name.clone(), span.clone());
        let file = raw.into_inner().scenario;
        let scenario = match load_scenario(&dir.join(&file), read) {
            Ok(scenario) => scenario,
            Err(source) => {
                problems.push(Problem::at(
                    span,
                    ComparisonProblem::Scenario {
                        variant: name,
                        source: Box::new(source),
                    },
                ));
                continue;
            }
        };
        if let Some(other) = scenarios.insert(scenario.name().clone(), name.clone()) {
            problems.push(Problem::at(
                span,
                ComparisonProblem::SameScenario {
                    variant: name,
                    other,
                    scenario: scenario.name().clone(),
                },
            ));
            continue;
        }
        if let Some((first, variant)) = loaded.first_key_value()
            && let Err(source) =
                verdict::alike(scenario.default_run(), variant.scenario.default_run())
        {
            problems.push(Problem::at(
                span,
                ComparisonProblem::Misfit {
                    variant: name,
                    first: first.clone(),
                    source,
                },
            ));
            continue;
        }
        loaded.insert(name, Variant { file, scenario });
    }
    let unloaded = NonEmpty::try_from_vec(problems).map_or(Ok(()), Err);
    (Variants { loaded, spans }, unloaded)
}

/// The scenario file at `path`, read with `read`, its route files too.
fn load_scenario(
    path: &Path,
    read: &mut impl FnMut(&Path) -> io::Result<String>,
) -> Result<Scenario, LoadError> {
    let text = read(path).map_err(|source| LoadError::Read {
        path: path.to_owned(),
        source,
    })?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    Scenario::parse(&text, dir, read).map_err(|error| LoadError::invalid(path, text, error))
}

/// `table`'s baselines: at least one, each a variant of `declared` once, none its variant.
///
/// # Errors
/// Each baseline that is not so, in the table's order, then [`ComparisonProblem::NoBaselines`]
/// without any.
fn baselines(
    table: &raw::Compared,
    declared: &BTreeSet<VariantName>,
) -> Result<NonEmpty<VariantName>, NonEmpty<ComparisonProblem>> {
    let mut seen = BTreeSet::new();
    let wrong: Vec<ComparisonProblem> = table
        .baselines
        .iter()
        .filter_map(|baseline| {
            if !declared.contains(baseline) {
                Some(ComparisonProblem::NotAVariant(baseline.clone()))
            } else if *baseline == table.variant {
                Some(ComparisonProblem::BaselineIsVariant(baseline.clone()))
            } else if !seen.insert(baseline) {
                Some(ComparisonProblem::BaselineTwice(baseline.clone()))
            } else {
                None
            }
        })
        .collect();
    let listed = NonEmpty::try_from_vec(table.baselines.clone())
        .ok()
        .ok_or_else(|| NonEmpty::new(ComparisonProblem::NoBaselines));
    both(NonEmpty::try_from_vec(wrong).map_or(Ok(()), Err), listed).map(|((), baselines)| baselines)
}

/// `problems` in the order of their positions in the file; problems without one first.
fn in_file_order(mut problems: NonEmpty<Problem>) -> NonEmpty<Problem> {
    // A stable sort keeps the order of the checks among problems at one place.
    problems.sort_by_key(|p| p.span.as_ref().map(|span| span.start));
    problems
}

/// Why a comparison file cannot be used.
#[derive(Debug, Error)]
pub enum ComparisonsLoadError {
    /// The file cannot be read.
    #[error("cannot read {}", path.display())]
    Read {
        /// The comparison file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The file is not a valid comparison file.
    #[error(transparent)]
    Invalid(Box<InvalidComparisons>),
}

impl ComparisonsLoadError {
    fn invalid(path: &Path, text: String, error: ComparisonsError) -> Self {
        Self::Invalid(Box::new(InvalidComparisons {
            path: path.to_owned(),
            text,
            error,
        }))
    }

    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Read { .. } => "comparison-unreadable",
            Self::Invalid(invalid) => match invalid.error {
                ComparisonsError::Toml(_) => "comparison-toml-invalid",
                ComparisonsError::Invalid(_) => "comparison-invalid",
            },
        }
    }
}

/// A comparison file that is not a valid one. Its display names the file and gives each problem
/// on its own line, with its line and column: `path:line:column: message`.
#[derive(Debug, Error)]
#[error("{}", Located { path, text, error })]
pub struct InvalidComparisons {
    path: PathBuf,
    text: String,
    #[source]
    error: ComparisonsError,
}

impl InvalidComparisons {
    /// The problems' kinds, in the file's order, which the tests compare; one for a TOML error.
    #[cfg(test)]
    pub(crate) fn kinds(&self) -> Vec<&'static str> {
        match &self.error {
            ComparisonsError::Toml(_) => vec!["toml"],
            ComparisonsError::Invalid(problems) => problems.iter().map(|p| p.kind.kind()).collect(),
        }
    }
}

/// Why a comparison file's text is not a valid one.
#[derive(Debug, Error)]
enum ComparisonsError {
    /// A syntax error, an unknown key, or a value of the wrong type or out of range.
    #[error("not a comparison file")]
    Toml(#[source] toml::de::Error),
    /// The values do not fit together; every problem found.
    #[error("{} problem(s) in the comparison file", .0.len())]
    Invalid(NonEmpty<Problem>),
}

/// A problem, and where in the text it is, when it is about one place.
#[derive(Debug)]
struct Problem {
    span: Option<Range<usize>>,
    kind: ComparisonProblem,
}

impl Problem {
    const fn at(span: Range<usize>, kind: ComparisonProblem) -> Self {
        Self {
            span: Some(span),
            kind,
        }
    }
}

/// What is wrong.
#[derive(Debug, Error)]
enum ComparisonProblem {
    /// A variant's scenario cannot be loaded.
    #[error("variant {variant}'s scenario")]
    Scenario {
        /// The variant.
        variant: VariantName,
        /// Why.
        #[source]
        source: Box<LoadError>,
    },
    /// Two variants of one scenario, whose runs could not be told apart.
    #[error(
        "variant {variant} has scenario {scenario}, as variant {other} has: a run is put in its \
         variant by its scenario's name"
    )]
    SameScenario {
        /// The variant.
        variant: VariantName,
        /// The earlier one.
        other: VariantName,
        /// Their scenario's name.
        scenario: ScenarioName,
    },
    /// A variant whose runs do not fit the first variant's.
    #[error("variant {variant}'s runs cannot be compared with variant {first}'s")]
    Misfit {
        /// The variant.
        variant: VariantName,
        /// The first variant.
        first: VariantName,
        /// Why.
        #[source]
        source: Misfit,
    },
    /// A variant no comparison names.
    #[error("variant {0} is compared by no [[compare]]")]
    Unused(VariantName),
    /// No `[[compare]]` table.
    #[error("the file has no [[compare]]: it compares nothing")]
    NoCompares,
    /// A variant the file does not declare.
    #[error("variant {0} is not one of [variants]")]
    NotAVariant(VariantName),
    /// No baselines.
    #[error("the list of baselines is empty")]
    NoBaselines,
    /// The variant among its own baselines.
    #[error("variant {0} is compared with itself")]
    BaselineIsVariant(VariantName),
    /// A baseline named twice.
    #[error("baseline {0} is named twice")]
    BaselineTwice(VariantName),
    /// An aggregation that does not apply to the metric's samples.
    #[error("{metric}: {aggregation} does not apply to its samples, which are {}", match metric {
        MetricKind::Trend(_) => "numbers (avg, min, max, med, p(N), count)",
        MetricKind::Rate(_) => "yes or no (rate, count)",
    })]
    NotForSamples {
        /// The metric.
        metric: MetricKind,
        /// The aggregation.
        aggregation: Aggregation,
    },
    /// A selection that a variant's scenario cannot measure.
    #[error("in variant {variant}'s scenario")]
    Selection {
        /// The variant.
        variant: VariantName,
        /// Why.
        #[source]
        source: AssertProblem,
    },
    /// A name an earlier comparison has.
    #[error("comparison name {0} is taken by an earlier [[compare]]")]
    NameTaken(CompareName),
}

impl ComparisonProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    const fn kind(&self) -> &'static str {
        match self {
            Self::Scenario { .. } => "variant-scenario-invalid",
            Self::SameScenario { .. } => "variant-same-scenario",
            Self::Misfit { .. } => "variant-misfit",
            Self::Unused(_) => "variant-unused",
            Self::NoCompares => "no-compares",
            Self::NotAVariant(_) => "not-a-variant",
            Self::NoBaselines => "no-baselines",
            Self::BaselineIsVariant(_) => "baseline-is-variant",
            Self::BaselineTwice(_) => "baseline-twice",
            Self::NotForSamples { .. } => "aggregation-not-for-samples",
            Self::Selection { source, .. } => source.kind(),
            Self::NameTaken(_) => "compare-name-taken",
        }
    }
}

/// A comparison file's error with its file and text, displayed one problem per line.
struct Located<'a> {
    path: &'a Path,
    text: &'a str,
    error: &'a ComparisonsError,
}

impl fmt::Display for Located<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.error {
            ComparisonsError::Toml(e) => self.line(f, e.span(), &e.message()),
            ComparisonsError::Invalid(problems) => {
                for (i, problem) in problems.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    self.line(f, problem.span.clone(), &ErrorChain(&problem.kind))?;
                }
                Ok(())
            }
        }
    }
}

impl Located<'_> {
    fn line(
        &self,
        f: &mut fmt::Formatter<'_>,
        span: Option<Range<usize>>,
        message: &dyn fmt::Display,
    ) -> fmt::Result {
        let path = self.path.display();
        match span {
            Some(span) => {
                let (line, column) = line_column(self.text, span.start);
                write!(f, "{path}:{line}:{column}: {message}")
            }
            None => write!(f, "{path}: {message}"),
        }
    }
}
