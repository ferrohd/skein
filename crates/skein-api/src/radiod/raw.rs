// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The JSON shapes of radiod's bodies where serde's derive alone would accept a body radiod never
//! sends; private, so only the checked types leave the module.

use serde::{Deserialize, Serialize};
use skein_common::config::CheckId;

use super::{BodyError, DownKind};

/// [`super::BandState`] as JSON has it. `run` is a variant with no fields rather than a unit
/// variant: serde ignores every other key of an internally tagged unit variant, which would accept
/// `{"state": "run", "reason": …}`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "state", deny_unknown_fields)]
pub(super) enum BandState {
    #[serde(rename = "run")]
    Run {},
    #[serde(rename = "down")]
    Down {
        reason: DownKind,
        #[serde(with = "crate::text::nullable")]
        check: Option<CheckId>,
    },
}

impl TryFrom<BandState> for super::BandState {
    type Error = BodyError;

    fn try_from(raw: BandState) -> Result<Self, Self::Error> {
        match raw {
            BandState::Run {} => Ok(Self::Run),
            BandState::Down { reason, check } if check == reason.check() => Ok(Self::Down(reason)),
            BandState::Down { reason, check } => Err(BodyError::CheckMismatch {
                reason,
                found: check,
            }),
        }
    }
}

impl From<super::BandState> for BandState {
    fn from(state: super::BandState) -> Self {
        match state {
            super::BandState::Run => Self::Run {},
            super::BandState::Down(reason) => Self::Down {
                reason,
                check: reason.check(),
            },
        }
    }
}
