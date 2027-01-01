// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A daemon's metrics (ADR-184 item 3, ADR-206 item 6): one registry, every name prefixed
//! `skein_<service>_`, counters and gauges labelled `kind` with an outcome's or an error's kind,
//! an enum whose every value has a series from the start (ADR-216), written as
//! OpenMetrics text at `/metrics`.

use std::collections::BTreeSet;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use prometheus_client::encoding::{EncodeLabelSet, EncodeMetric};
use prometheus_client::metrics::TypedMetric;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::registry::Registry;
use skein_common::error::{HasKind as _, Kind};
use strum::VariantArray as _;

use crate::{Service, TaskCause, TaskEnd, TaskEndKind};

/// A metric's name, without the `skein_<service>_` prefix and a counter's `_total` suffix, which
/// prometheus-client adds: a lowercase letter, then lowercase letters, digits and `_` (`plans`,
/// `band_state`). prometheus-client checks no name, so this type does; a constant at compile
/// time.
///
/// ```compile_fail,E0080
/// use skein_runtime::MetricName;
/// const UPPERCASE: MetricName = MetricName::new("Plans");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MetricName(&'static str);

impl MetricName {
    /// The metric `name`.
    ///
    /// # Panics
    /// If `name` is no metric name (see the type), starts with `skein_` or ends with `_total`: in
    /// a constant, at compile time.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        assert!(
            is_metric_name(name.as_bytes()),
            "a metric name is [a-z][a-z0-9_]*, without `skein_` or `_total`"
        );
        Self(name)
    }
}

/// A metric's help: one line, without a final `.`, which prometheus-client adds, and without `\`
/// or `"`, which it would write unescaped. A constant is checked at compile time.
///
/// ```compile_fail,E0080
/// use skein_runtime::Help;
/// const TWO_LINES: Help = Help::new("The plans\nmade");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Help(&'static str);

impl Help {
    /// The help `text`.
    ///
    /// # Panics
    /// If `text` is empty, ends with `.`, or holds a line break, `\` or `"`: in a constant, at
    /// compile time.
    #[must_use]
    pub const fn new(text: &'static str) -> Self {
        assert!(
            is_help(text.as_bytes()),
            "a metric's help is one line, without `\\`, `\"` or a final `.`"
        );
        Self(text)
    }
}

/// The label of every series here: the kind it counts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct KindLabel {
    kind: &'static str,
}

/// A daemon's metrics while they are declared: [`build`](Self::build) freezes them.
#[derive(Debug)]
#[must_use = "metrics are served only once built"]
pub struct MetricsBuilder {
    registry: Registry,
    /// The names registered, as prometheus-client does not refuse a second family of one name.
    names: BTreeSet<&'static str>,
}

impl MetricsBuilder {
    /// The metrics of `service`, every name prefixed `skein_<service>_` (ADR-206 item 6).
    pub fn new(service: Service) -> Self {
        Self {
            registry: Registry::with_prefix(format!("skein_{service}")),
            names: BTreeSet::new(),
        }
    }

    /// A counter with a series per kind `K`, labelled `kind` with its text form, each at zero from
    /// the start: an outcome's reasons, or an error's kinds (`HasKind::Kind`). `K` is a [`Kind`],
    /// so no enum becomes a series without ADR-216's contract. The page lists a family's series in
    /// no set order.
    ///
    /// # Panics
    /// If `name` is registered already.
    pub fn counter_by_kind<K>(&mut self, name: MetricName, help: Help) -> KindCounter<K>
    where
        K: Kind,
    {
        KindCounter {
            family: self.family_by_kind::<K, Counter>(name, help),
            kinds: PhantomData,
        }
    }

    /// A gauge with a series per kind `K`, labelled `kind` with its text form, each at zero from
    /// the start.
    ///
    /// # Panics
    /// If `name` is registered already.
    pub fn gauge_by_kind<K>(&mut self, name: MetricName, help: Help) -> KindGauge<K>
    where
        K: Kind,
    {
        KindGauge {
            family: self.family_by_kind::<K, Gauge>(name, help),
            kinds: PhantomData,
        }
    }

    /// A counter of the ends of the daemon's supervised tasks, labelled `kind` (the end's,
    /// [`TaskEndKind`]) and `cause` (a failed task's own error kind, its [`TaskCause`]; empty for
    /// any other end). Each end but a failure is at zero from the start; the failures of each
    /// error kind the daemon's tasks have are too once [`TaskEndCounter::with_causes`] names it,
    /// else a failure's series starts at its first count.
    ///
    /// # Panics
    /// If `name` is registered already.
    pub fn task_end_counter(&mut self, name: MetricName, help: Help) -> TaskEndCounter {
        self.claim(name);
        let family = Family::<TaskEndLabels, Counter>::default();
        for &kind in TaskEndKind::VARIANTS {
            match kind {
                TaskEndKind::Failed => {}
                TaskEndKind::Returned | TaskEndKind::Panicked | TaskEndKind::Aborted => {
                    drop(family.get_or_create(&TaskEndLabels {
                        kind: kind.into(),
                        cause: "",
                    }));
                }
            }
        }
        self.registry.register(name.0, help.0, family.clone());
        TaskEndCounter { family }
    }

    /// Takes `name` for one family.
    ///
    /// # Panics
    /// If `name` is registered already.
    fn claim(&mut self, name: MetricName) {
        assert!(
            self.names.insert(name.0),
            "the metric {} is registered twice",
            name.0
        );
    }

    /// A family of metrics `M` of `name`, with a series per kind `K` from the start.
    fn family_by_kind<K, M>(&mut self, name: MetricName, help: Help) -> Family<KindLabel, M>
    where
        K: Kind,
        M: EncodeMetric + TypedMetric + Default + Clone + fmt::Debug + Send + Sync + 'static,
    {
        self.claim(name);
        let family = Family::<KindLabel, M>::default();
        for &kind in K::VARIANTS {
            drop(family.get_or_create(&KindLabel { kind: kind.into() }));
        }
        self.registry.register(name.0, help.0, family.clone());
        family
    }

    /// The metrics, declared: the server writes them at `/metrics`.
    #[must_use]
    pub fn build(self) -> Metrics {
        Metrics(Arc::new(self.registry))
    }
}

/// A daemon's metrics, declared; its counters and gauges go on counting.
#[derive(Debug, Clone)]
pub struct Metrics(Arc<Registry>);

impl Metrics {
    /// The OpenMetrics text of every series, ending `# EOF`.
    pub(crate) fn text(&self) -> Result<String, fmt::Error> {
        let mut text = String::new();
        prometheus_client::encoding::text::encode(&mut text, &self.0)?;
        Ok(text)
    }
}

/// A counter labelled by the kinds `K`.
#[derive(Debug, Clone)]
#[must_use = "a counter counts only through its handle"]
pub struct KindCounter<K> {
    family: Family<KindLabel, Counter>,
    kinds: PhantomData<fn(K)>,
}

impl<K: Kind> KindCounter<K> {
    /// Counts one of `kind`: for an error, `counter.inc(error.kind())`.
    pub fn inc(&self, kind: K) {
        self.family
            .get_or_create(&KindLabel { kind: kind.into() })
            .inc();
    }
}

/// The labels of a task's end: its kind, and a failed task's own error kind.
#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct TaskEndLabels {
    kind: &'static str,
    cause: &'static str,
}

/// A counter of the ends of a daemon's supervised tasks, by their kind and a failure's cause.
#[derive(Debug, Clone)]
#[must_use = "a counter counts only through its handle"]
pub struct TaskEndCounter {
    family: Family<TaskEndLabels, Counter>,
}

impl TaskEndCounter {
    /// The counter with a failure of each kind of `K`, the error kind of some of the daemon's
    /// tasks, at zero from the start.
    pub fn with_causes<K: Kind>(self) -> Self {
        for &cause in K::VARIANTS {
            drop(self.family.get_or_create(&TaskEndLabels {
                kind: TaskEndKind::Failed.into(),
                cause: TaskCause::of(cause).as_str(),
            }));
        }
        self
    }

    /// Counts `end`.
    pub fn inc(&self, end: &TaskEnd) {
        let labels = TaskEndLabels {
            kind: end.kind().into(),
            cause: end.cause().map_or("", TaskCause::as_str),
        };
        self.family.get_or_create(&labels).inc();
    }
}

/// A gauge labelled by the kinds `K`.
#[derive(Debug, Clone)]
#[must_use = "a gauge is set only through its handle"]
pub struct KindGauge<K> {
    family: Family<KindLabel, Gauge>,
    kinds: PhantomData<fn(K)>,
}

impl<K: Kind> KindGauge<K> {
    /// Sets `kind`'s value to `value`.
    pub fn set(&self, kind: K, value: i64) {
        self.family
            .get_or_create(&KindLabel { kind: kind.into() })
            .set(value);
    }
}

/// Whether `bytes` is a metric name: `[a-z][a-z0-9_]*`, without `skein_` or `_total`.
const fn is_metric_name(bytes: &[u8]) -> bool {
    matches!(bytes.first(), Some(b'a'..=b'z'))
        && all_name_characters(bytes)
        && !starts_with(bytes, b"skein_")
        && !ends_with(bytes, b"_total")
}

/// Whether every byte of `bytes` is a lowercase letter, a digit or `_`.
const fn all_name_characters(bytes: &[u8]) -> bool {
    match bytes {
        [] => true,
        [first, rest @ ..] => {
            matches!(*first, b'a'..=b'z' | b'0'..=b'9' | b'_') && all_name_characters(rest)
        }
    }
}

/// Whether `bytes` is a metric's help: not empty, one line, no `\` or `"`, no final `.`.
const fn is_help(bytes: &[u8]) -> bool {
    !bytes.is_empty() && no_escaped_character(bytes) && !ends_with(bytes, b".")
}

/// Whether `bytes` holds none of the characters OpenMetrics escapes in a help: `\n`, `\`, `"`.
const fn no_escaped_character(bytes: &[u8]) -> bool {
    match bytes {
        [] => true,
        [first, rest @ ..] => !matches!(*first, b'\n' | b'\\' | b'"') && no_escaped_character(rest),
    }
}

/// Whether `bytes` starts with `prefix`.
const fn starts_with(bytes: &[u8], prefix: &[u8]) -> bool {
    match (bytes, prefix) {
        (_, []) => true,
        ([byte, rest @ ..], [expected, prefix @ ..]) => {
            *byte == *expected && starts_with(rest, prefix)
        }
        ([], [_, ..]) => false,
    }
}

/// Whether `bytes` ends with `suffix`.
const fn ends_with(bytes: &[u8], suffix: &[u8]) -> bool {
    match (bytes, suffix) {
        (_, []) => true,
        ([rest @ .., byte], [suffix @ .., expected]) => {
            *byte == *expected && ends_with(rest, suffix)
        }
        ([], [.., _]) => false,
    }
}

#[cfg(test)]
mod tests;
