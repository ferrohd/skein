// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An `[[assert]]` table as serde reads it (ADR-127): what it measures and when, each value
//! checked as it is read; `asserts::check` checks it against the scenario's flows and nodes.

use serde::Deserialize;
use skein_common::identity::NodeId;
use skein_common::regulatory::Band;

use crate::records::AirtimeCategory;
use crate::scenario::asserts::{AssertName, MetricKind, Threshold};
use crate::scenario::events::EventKind;
use crate::scenario::values::FlowName;
use crate::units::{PositiveSeconds, Seconds};

/// `[[assert]]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawAssert {
    pub(crate) name: Option<AssertName>,
    pub(crate) metric: MetricKind,
    pub(crate) flow: Option<FlowName>,
    pub(crate) sender: Option<NodeId>,
    pub(crate) receiver: Option<NodeId>,
    pub(crate) node: Option<NodeId>,
    pub(crate) originator: Option<NodeId>,
    pub(crate) event: Option<EventKind>,
    pub(crate) band: Option<Band>,
    pub(crate) category: Option<AirtimeCategory>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) thresholds: Vec<Threshold>,
}
