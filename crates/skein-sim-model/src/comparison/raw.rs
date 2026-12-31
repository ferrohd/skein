// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison file as serde reads it (ADR-173): each value checked as it is read; `check` loads
//! the variants' scenarios and checks each `[[compare]]` table against them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;
use skein_common::identity::NodeId;
use skein_common::radio::Band;
use toml::Spanned;

use super::{Bound, CompareName, ComparisonName, VariantName};
use crate::records::AirtimeCategory;
use crate::scenario::{Aggregation, EventKind, FlowName, MetricKind, Selection};
use crate::units::{PositiveSeconds, Seconds};

/// The whole file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Comparisons {
    pub(super) name: ComparisonName,
    #[serde(default)]
    pub(super) variants: BTreeMap<VariantName, Spanned<Variant>>,
    /// `[[compare]]`.
    #[serde(default, rename = "compare")]
    pub(super) compares: Vec<Spanned<Compare>>,
}

/// `[variants.<name>]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Variant {
    /// The scenario file its runs ran: absolute, or within the comparison file's directory.
    pub(super) scenario: PathBuf,
}

/// `[[compare]]`: an `[[assert]]` table's selection, then what it compares.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Compare {
    pub(super) name: Option<CompareName>,
    pub(super) metric: MetricKind,
    pub(super) flow: Option<FlowName>,
    pub(super) sender: Option<NodeId>,
    pub(super) receiver: Option<NodeId>,
    pub(super) node: Option<NodeId>,
    pub(super) originator: Option<NodeId>,
    pub(super) event: Option<EventKind>,
    pub(super) band: Option<Band>,
    pub(super) category: Option<AirtimeCategory>,
    pub(super) start_s: Option<Seconds>,
    pub(super) duration_s: Option<PositiveSeconds>,
    pub(super) aggregation: Aggregation,
    pub(super) variant: VariantName,
    pub(super) baselines: Vec<VariantName>,
    #[serde(default)]
    pub(super) thresholds: Vec<Bound>,
}

/// What a `[[compare]]` table compares, besides what it selects.
#[derive(Debug)]
pub(super) struct Compared {
    pub(super) aggregation: Aggregation,
    pub(super) variant: VariantName,
    pub(super) baselines: Vec<VariantName>,
    pub(super) thresholds: Vec<Bound>,
}

impl Compare {
    /// Its name, its metric, what it selects of the metric's samples, and what it compares.
    pub(super) fn split(self) -> (Option<CompareName>, MetricKind, Selection, Compared) {
        let Self {
            name,
            metric,
            flow,
            sender,
            receiver,
            node,
            originator,
            event,
            band,
            category,
            start_s,
            duration_s,
            aggregation,
            variant,
            baselines,
            thresholds,
        } = self;
        let selection = Selection {
            flow,
            sender,
            receiver,
            node,
            originator,
            event,
            band,
            category,
            start_s,
            duration_s,
        };
        let compared = Compared {
            aggregation,
            variant,
            baselines,
            thresholds,
        };
        (name, metric, selection, compared)
    }
}
