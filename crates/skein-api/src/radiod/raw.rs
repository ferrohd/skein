// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The JSON shapes of radiod's bodies where serde's derive alone would accept a body radiod never
//! sends; private, so only the checked types leave the module.

use serde::{Deserialize, Deserializer, Serialize};
use skein_common::config::CheckId;

use super::{BodyError, DownKind, DownReason, MissingItems};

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
        reason: DownKind,
        #[serde(with = "crate::text::nullable")]
        check: Option<CheckId>,
        /// Only for `not-provisioned`, which always has it; never `null`.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        missing: Option<MissingItems>,
    },
}

/// A key that is there has a value: `"missing": null` is refused, where serde's derive would read
/// it as an absent key.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<MissingItems>, D::Error> {
    MissingItems::deserialize(deserializer).map(Some)
}

impl TryFrom<BandState> for super::BandState {
    type Error = BodyError;

    fn try_from(raw: BandState) -> Result<Self, Self::Error> {
        let (kind, check, missing) = match raw {
            BandState::Run {} => return Ok(Self::Run),
            BandState::Down {
                reason,
                check,
                missing,
            } => (reason, check, missing),
        };
        if check != kind.check() {
            return Err(BodyError::CheckMismatch {
                reason: kind,
                found: check,
            });
        }
        let has_items = missing.is_some();
        let without_items = |reason: DownReason| {
            if has_items {
                Err(BodyError::MissingItemsWithout(kind))
            } else {
                Ok(reason)
            }
        };
        let reason = match kind {
            DownKind::NotProvisioned => missing
                .map(DownReason::NotProvisioned)
                .ok_or(BodyError::NotProvisionedWithoutItems),
            DownKind::Unreadable => without_items(DownReason::Unreadable),
            DownKind::DisabledInImage => without_items(DownReason::DisabledInImage),
            DownKind::CallsignRequired => without_items(DownReason::CallsignRequired),
            DownKind::MountingUnset => without_items(DownReason::MountingUnset),
            DownKind::MountingForbids => without_items(DownReason::MountingForbids),
            DownKind::Antenna => without_items(DownReason::Antenna),
            DownKind::TxPowerBelowMinimum => without_items(DownReason::TxPowerBelowMinimum),
        }?;
        Ok(Self::Down(reason))
    }
}

impl From<super::BandState> for BandState {
    fn from(state: super::BandState) -> Self {
        match state {
            super::BandState::Run => Self::Run {},
            super::BandState::Down(reason) => Self::Down {
                reason: reason.kind(),
                check: reason.check(),
                missing: match reason {
                    DownReason::NotProvisioned(items) => Some(items),
                    DownReason::Unreadable
                    | DownReason::DisabledInImage
                    | DownReason::CallsignRequired
                    | DownReason::MountingUnset
                    | DownReason::MountingForbids
                    | DownReason::Antenna
                    | DownReason::TxPowerBelowMinimum => None,
                },
            },
        }
    }
}
