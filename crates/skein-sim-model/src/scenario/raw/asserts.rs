// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An `[[assert]]` table as serde reads it (ADR-127): what it measures and when, each value
//! checked as it is read; `asserts::check` checks it against the scenario's flows and nodes.
//! A `[[compare]]` table selects as an assert does ([`Selection`], ADR-173). A scenario reads its
//! nodes as written (`NodeRef`), and each run resolves them into node IDs ([`RawAssert::resolve`]).

use serde::Deserialize;
use skein_common::identity::NodeId;
use skein_common::radio::Band;

use crate::airtime::AirtimeCategory;
use crate::scenario::asserts::check::Selection;
use crate::scenario::asserts::{AssertName, MetricKind, Threshold};
use crate::scenario::events::EventKind;
use crate::scenario::targets::{NodeRef, Resolve, TargetProblem};
use crate::scenario::values::FlowName;
use crate::units::{PositiveSeconds, Seconds};

/// `[[assert]]`. `N` is how it names a node: as written, or resolved into an ID.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawAssert<N = NodeId> {
    pub(crate) name: Option<AssertName>,
    pub(crate) metric: MetricKind,
    pub(crate) flow: Option<FlowName>,
    pub(crate) sender: Option<N>,
    pub(crate) receiver: Option<N>,
    pub(crate) node: Option<N>,
    pub(crate) originator: Option<N>,
    pub(crate) event: Option<EventKind>,
    pub(crate) band: Option<Band>,
    pub(crate) category: Option<AirtimeCategory>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) thresholds: Vec<Threshold>,
}

impl RawAssert<NodeRef> {
    /// The table with its nodes resolved in a run.
    ///
    /// # Errors
    /// [`TargetProblem`] for the first node that is none of the run's.
    pub(crate) fn resolve(&self, run: &mut impl Resolve) -> Result<RawAssert, TargetProblem> {
        let mut node = |target: &Option<NodeRef>| target.as_ref().map(|t| run.node(t)).transpose();
        Ok(RawAssert {
            name: self.name.clone(),
            metric: self.metric,
            flow: self.flow.clone(),
            sender: node(&self.sender)?,
            receiver: node(&self.receiver)?,
            node: node(&self.node)?,
            originator: node(&self.originator)?,
            event: self.event,
            band: self.band,
            category: self.category,
            start_s: self.start_s,
            duration_s: self.duration_s,
            thresholds: self.thresholds.clone(),
        })
    }
}

impl<N> RawAssert<N> {
    /// Its name, its metric, what it selects of the metric's samples, and its thresholds.
    pub(crate) fn split(self) -> (Option<AssertName>, MetricKind, Selection<N>, Vec<Threshold>) {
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
        (name, metric, selection, thresholds)
    }
}
