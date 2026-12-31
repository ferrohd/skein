// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The JSON shapes of radiod's bodies where serde's derive alone would accept a body radiod never
//! sends, or where a field is a list of the domain's enums by their text forms; private, so only
//! the checked types leave the module.

use serde::{Deserialize, Deserializer, Serialize};
use skein_common::radio::PerBand;
use skein_config::{CheckId, DownReasonKind, MissingItemKind};
use skein_radio_core::{BandActionKind, OutcomeKind};

use super::{BodyError, Down};

/// [`super::BandState`] as JSON has it. `run` is a variant with no fields rather than a unit
/// variant: serde ignores every other key of an internally tagged unit variant, which would accept
/// `{"state": "run", "reason": …}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", deny_unknown_fields)]
pub(super) enum BandState {
    #[serde(rename = "run")]
    Run {},
    #[serde(rename = "down")]
    Down {
        #[serde(with = "crate::text")]
        reason: DownReasonKind,
        #[serde(with = "crate::text::nullable")]
        check: Option<CheckId>,
        /// Only for `not-provisioned`, which always has it; never `null`.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        missing: Option<super::MissingItems>,
    },
}

/// A key that is there has a value: `"missing": null` is refused, where serde's derive would read
/// it as an absent key.
fn present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<super::MissingItems>, D::Error> {
    super::MissingItems::deserialize(deserializer).map(Some)
}

impl TryFrom<BandState> for super::BandState {
    type Error = BodyError;

    fn try_from(raw: BandState) -> Result<Self, Self::Error> {
        let (reason, check, missing) = match raw {
            BandState::Run {} => return Ok(Self::Run),
            BandState::Down {
                reason,
                check,
                missing,
            } => (reason, check, missing),
        };
        if check != reason.check() {
            return Err(BodyError::CheckMismatch {
                reason,
                found: check,
            });
        }
        let down = match missing {
            Some(items) if reason == DownReasonKind::NotProvisioned => Down::not_provisioned(items),
            Some(_) => return Err(BodyError::MissingItemsWithout(reason)),
            None => Down::new(reason)?,
        };
        Ok(Self::Down(down))
    }
}

impl From<super::BandState> for BandState {
    fn from(state: super::BandState) -> Self {
        match state {
            super::BandState::Run => Self::Run {},
            super::BandState::Down(down) => Self::Down {
                reason: down.reason,
                check: down.check(),
                missing: down.missing,
            },
        }
    }
}

/// [`super::MissingItems`] as JSON has it: the items' text forms, in the order given.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct MissingItems(#[serde(with = "crate::text::list")] Vec<MissingItemKind>);

impl TryFrom<MissingItems> for super::MissingItems {
    type Error = BodyError;

    fn try_from(raw: MissingItems) -> Result<Self, Self::Error> {
        Self::try_from(raw.0)
    }
}

impl From<super::MissingItems> for MissingItems {
    fn from(items: super::MissingItems) -> Self {
        Self(items.into())
    }
}

/// [`super::LastPlan`] as JSON has it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LastPlan {
    #[serde(with = "crate::text")]
    outcome: OutcomeKind,
    #[serde(serialize_with = "crate::per_band::serialize")]
    bands: PerBand<super::BandSteps>,
}

impl TryFrom<LastPlan> for super::LastPlan {
    type Error = BodyError;

    fn try_from(raw: LastPlan) -> Result<Self, Self::Error> {
        Self::new(raw.outcome, raw.bands)
    }
}

impl From<super::LastPlan> for LastPlan {
    fn from(plan: super::LastPlan) -> Self {
        Self {
            outcome: plan.outcome,
            bands: plan.bands,
        }
    }
}

/// [`super::Action`] as JSON has it: the action's text form, and its reason's text, which only
/// the action says how to read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Action {
    #[serde(with = "crate::text")]
    action: BandActionKind,
    reason: String,
}

impl TryFrom<Action> for super::Action {
    type Error = BodyError;

    fn try_from(raw: Action) -> Result<Self, Self::Error> {
        let reason = raw.reason.as_str();
        match raw.action {
            BandActionKind::Stop => reason.parse().map(Self::Stop),
            BandActionKind::SetRegdomain => reason.parse().map(Self::SetRegdomain),
            BandActionKind::SetCoverageClass => reason.parse().map(Self::SetCoverageClass),
            BandActionKind::CreateInterface => reason.parse().map(Self::CreateInterface),
            BandActionKind::Ipv6Off => reason.parse().map(Self::Ipv6Off),
            BandActionKind::SetTxPower => reason.parse().map(Self::SetTxPower),
            BandActionKind::Start => reason.parse().map(Self::Start),
            BandActionKind::SetMeshNolearn => reason.parse().map(Self::SetMeshNolearn),
        }
        .map_err(BodyError::UnknownReason)
    }
}

impl From<super::Action> for Action {
    fn from(action: super::Action) -> Self {
        Self {
            action: action.kind(),
            reason: action.reason().to_owned(),
        }
    }
}
