// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! How each band's signal fades with distance (08 §2.2, ADR-101): the model, its parameters and
//! 08 §2.2's placeholders, from which the link budget computes a link.

use serde::Deserialize;
use skein_common::name::{TextForm, UnknownName};
use skein_common::regulatory::{Band, PerBand};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use crate::units::{PathLossExponent, Shadowing};

/// The propagation of each band in 08 §2.2: placeholders until the x86 RF bench calibrates them
/// (HW-M2). Path-loss exponents 3.0 and 3.3; shadowing 6 and 8 dB.
const PLACEHOLDERS: PerBand<Propagation> = PerBand::new(
    Propagation::LogNormalShadowing {
        exponent: PathLossExponent::constant(3.0),
        shadowing: Shadowing::constant(6.0),
    },
    Propagation::LogNormalShadowing {
        exponent: PathLossExponent::constant(3.3),
        shadowing: Shadowing::constant(8.0),
    },
);

/// How a band's signal fades with distance. S2.07 computes the SNR from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Propagation {
    /// Log-distance path loss with a Gaussian shadowing term (ported from Mininet-WiFi, ADR-049).
    LogNormalShadowing {
        /// Path-loss exponent.
        exponent: PathLossExponent,
        /// Standard deviation of the shadowing, dB.
        shadowing: Shadowing,
    },
}

impl Propagation {
    /// 08 §2.2's placeholder for `band`.
    #[must_use]
    pub(crate) const fn placeholder(band: Band) -> Self {
        *PLACEHOLDERS.get(band)
    }

    /// The placeholder of `band` with the parts a scenario sets replaced.
    pub(crate) fn with(
        band: Band,
        model: Option<PropagationModel>,
        exponent: Option<PathLossExponent>,
        shadowing: Option<Shadowing>,
    ) -> Self {
        match (
            model.unwrap_or(PropagationModel::LogNormalShadowing),
            Self::placeholder(band),
        ) {
            (
                PropagationModel::LogNormalShadowing,
                Self::LogNormalShadowing {
                    exponent: e,
                    shadowing: s,
                },
            ) => Self::LogNormalShadowing {
                exponent: exponent.unwrap_or(e),
                shadowing: shadowing.unwrap_or(s),
            },
        }
    }
}

/// A propagation model by name (`[bands.<band>] model`). The text form is the name in a scenario.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub(crate) enum PropagationModel {
    /// [`Propagation::LogNormalShadowing`].
    #[strum(to_string = "log_normal_shadowing")]
    LogNormalShadowing,
}

impl TextForm for PropagationModel {
    const WHAT: &'static str = "propagation model";
}

impl TryFrom<String> for PropagationModel {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// The propagation of each band.
pub(crate) type Bands = PerBand<Propagation>;

#[cfg(test)]
mod tests;
