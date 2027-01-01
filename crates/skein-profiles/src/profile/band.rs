// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The data of each band: the `mesh24` channel, the allowed `mesh5` pairs and how one is chosen,
//! power limits and DFS (05 §2.1).

use std::num::NonZeroUsize;
use std::time::Duration;

use serde::Deserialize;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Channel24, FreqRange, Pair40};
use skein_common::units::Dbm;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::raw::{RawDfs, RawMesh5, RawMesh24};

/// How the operating `mesh5` pair is chosen (05 §3.4). The text form is the name in the profile
/// data.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub enum ChannelSelection {
    /// `chan-seq-v1`: order of the allowed pairs from a hash of the mesh ID (ADR-060).
    #[strum(to_string = "hash(meshId)")]
    MeshIdHash,
}

impl TextForm for ChannelSelection {
    const WHAT: &'static str = "channel selection";
}

impl TryFrom<String> for ChannelSelection {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// Whether a band waits for radar detection before transmitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dfs {
    /// No DFS.
    Off,
    /// DFS with a channel availability check of `cac` before transmitting.
    On {
        /// Channel availability check duration.
        cac: Duration,
    },
}

/// The profile data's `dfs` and `cacS`: `cacS` is the check's length with DFS on, and ignored
/// without it. Every value Nix's type allows is taken, a zero `cacS` with DFS on too: A2 is Nix's
/// check, not the parse's (ADR-076).
impl From<RawDfs> for Dfs {
    fn from(raw: RawDfs) -> Self {
        let RawDfs { dfs, cac_s } = raw;
        if dfs {
            Self::On {
                cac: Duration::from_secs(cac_s),
            }
        } else {
            Self::Off
        }
    }
}

/// A band's EIRP limit (`maxEirpDbm`, 05 §2.1): the name of the first argument of
/// [`PowerLimits::new`], so the two limits cannot be swapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MaxEirp(pub(crate) Dbm);

/// A band's conducted-power cap at the card port (`maxConductedDbm`, 05 §2.1): the name of the
/// second argument of [`PowerLimits::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MaxConducted(pub(crate) Dbm);

/// The power limits a profile sets on a band (05 §2.1); either may be absent. They are the limits
/// of the TX power formula (05 §2.3), so only profile data, which Nix checked (ADR-076), makes
/// them: production code outside the crate reads them from a band's [`BandLimits`] and makes up
/// none, not even limits that limit nothing (tests take theirs from `skein_profiles::testing`,
/// ADR-200):
///
/// ```compile_fail,E0624
/// use skein_profiles::PowerLimits;
/// let unlimited = PowerLimits::new(None, None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PowerLimits {
    max_eirp: Option<MaxEirp>,
    max_conducted: Option<MaxConducted>,
}

impl PowerLimits {
    /// Limits from profile data (`maxEirpDbm`, `maxConductedDbm`), or the L5 reference data of the
    /// formula's tables (05 §6). Each limit is named by its type, so a conducted cap passed as the
    /// EIRP limit does not compile.
    #[must_use]
    pub(crate) const fn new(
        max_eirp: Option<MaxEirp>,
        max_conducted: Option<MaxConducted>,
    ) -> Self {
        Self {
            max_eirp,
            max_conducted,
        }
    }

    /// The EIRP limit (`maxEirpDbm`), if the profile sets one.
    #[must_use]
    pub const fn max_eirp(self) -> Option<Dbm> {
        match self.max_eirp {
            Some(MaxEirp(dbm)) => Some(dbm),
            None => None,
        }
    }

    /// The conducted-power cap at the card port (`maxConductedDbm`), if the profile sets one.
    #[must_use]
    pub const fn max_conducted(self) -> Option<Dbm> {
        match self.max_conducted {
            Some(MaxConducted(dbm)) => Some(dbm),
            None => None,
        }
    }
}

/// A band's power limits and DFS: the profile fields both bands share (05 §2.1).
///
/// It mirrors Nix's `bandCommon` (`nix/lib/profile-types.nix`), the options both band types
/// extend: `maxEirpDbm` and `maxConductedDbm` (the limits of the TX power formula, 05 §2.3), `dfs`
/// and `cacS`. Its other option, `widthMHz`, is the type's (40 MHz, ADR-123) and leaves no value
/// to hold. Only the profile data makes one, so the limits the TX power formula takes from it
/// (05 §2.3) are a shipped profile's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BandLimits {
    power: PowerLimits,
    dfs: Dfs,
}

impl BandLimits {
    /// From the profile fields `maxEirpDbm`, `maxConductedDbm`, and `dfs` with `cacS`. Each limit
    /// is named by its type, as in [`PowerLimits::new`], so the two cannot be swapped.
    const fn from_fields(
        max_eirp: Option<MaxEirp>,
        max_conducted: Option<MaxConducted>,
        dfs: Dfs,
    ) -> Self {
        Self {
            power: PowerLimits::new(max_eirp, max_conducted),
            dfs,
        }
    }

    /// Maximum EIRP (`None`: no EIRP rule, L5 only).
    #[must_use]
    pub const fn max_eirp(self) -> Option<Dbm> {
        self.power.max_eirp()
    }

    /// Conducted power cap at the card port, if any.
    #[must_use]
    pub const fn max_conducted(self) -> Option<Dbm> {
        self.power.max_conducted()
    }

    /// The limits of the TX power formula (05 §2.3).
    #[must_use]
    pub const fn power_limits(self) -> PowerLimits {
        self.power
    }

    /// DFS behaviour.
    #[must_use]
    pub const fn dfs(self) -> Dfs {
        self.dfs
    }
}

/// A malformed profile value that serde alone cannot reject.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProfileError {
    /// The channel width is not 40 MHz.
    #[error("width must be 40 MHz, got {0}")]
    Width(u64),
    /// `allowedPairs` is empty.
    #[error("allowedPairs is empty")]
    NoPairs,
    /// A pair appears twice in `allowedPairs`.
    #[error("allowedPairs contains {0} twice")]
    DuplicatePair(Pair40),
}

/// `mesh24`: one fixed HE40 channel pair (05 §2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mesh24Band {
    channel: Channel24,
    limits: BandLimits,
}

impl From<RawMesh24> for Mesh24Band {
    fn from(raw: RawMesh24) -> Self {
        let RawMesh24 {
            channel,
            width: (),
            max_eirp_dbm,
            max_conducted_dbm,
            dfs,
            cac_s,
        } = raw;
        Self {
            channel,
            limits: BandLimits::from_fields(
                max_eirp_dbm.map(MaxEirp),
                max_conducted_dbm.map(MaxConducted),
                RawDfs { dfs, cac_s }.into(),
            ),
        }
    }
}

impl Mesh24Band {
    /// Primary 20 MHz channel; the HE40 pair is this channel and the one 4 above.
    #[must_use]
    pub const fn channel(&self) -> Channel24 {
        self.channel
    }

    /// The HE40 block.
    #[must_use]
    pub fn block(&self) -> FreqRange {
        self.channel.he40_block()
    }

    /// Power limits and DFS.
    #[must_use]
    pub const fn limits(&self) -> BandLimits {
        self.limits
    }
}

/// The allowed `mesh5` pairs: never empty, no duplicates, in canonical order (ascending primary
/// channel, ADR-078), whatever order the profile data lists them in. This is the input of
/// `chan-seq-v1`, so the order is part of the type rather than a convention.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<Pair40>")]
pub struct AllowedPairs(NonEmpty<Pair40>);

impl TryFrom<Vec<Pair40>> for AllowedPairs {
    type Error = ProfileError;

    fn try_from(mut pairs: Vec<Pair40>) -> Result<Self, Self::Error> {
        // Pair40 orders by primary channel, the canonical order.
        pairs.sort_unstable();
        if let Some(dup) = pairs
            .windows(2)
            .find_map(|w| (w[0] == w[1]).then_some(w[0]))
        {
            return Err(ProfileError::DuplicatePair(dup));
        }
        NonEmpty::try_from_vec(pairs)
            .ok()
            .map(Self)
            .ok_or(ProfileError::NoPairs)
    }
}

impl AllowedPairs {
    /// The lowest pair.
    #[must_use]
    pub fn first(&self) -> Pair40 {
        *self.0.first()
    }

    /// The number of pairs.
    #[must_use]
    pub fn count(&self) -> NonZeroUsize {
        self.0.len_nonzero()
    }

    /// The pairs in canonical order.
    pub fn iter(&self) -> impl Iterator<Item = Pair40> + '_ {
        self.0.iter().copied()
    }

    /// The pairs in canonical order, as a list a caller may reorder.
    #[must_use]
    pub fn to_non_empty(&self) -> NonEmpty<Pair40> {
        self.0.clone()
    }
}

/// `mesh5`: allowed pairs and how the operating one is chosen (05 §2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mesh5Band {
    pairs: AllowedPairs,
    selection: ChannelSelection,
    limits: BandLimits,
}

impl From<RawMesh5> for Mesh5Band {
    fn from(raw: RawMesh5) -> Self {
        let RawMesh5 {
            allowed_pairs,
            channel_selection,
            width: (),
            max_eirp_dbm,
            max_conducted_dbm,
            dfs,
            cac_s,
        } = raw;
        Self {
            pairs: allowed_pairs,
            selection: channel_selection,
            limits: BandLimits::from_fields(
                max_eirp_dbm.map(MaxEirp),
                max_conducted_dbm.map(MaxConducted),
                RawDfs { dfs, cac_s }.into(),
            ),
        }
    }
}

impl Mesh5Band {
    /// The allowed pairs.
    #[must_use]
    pub const fn pairs(&self) -> &AllowedPairs {
        &self.pairs
    }

    /// How the operating pair is chosen.
    #[must_use]
    pub const fn selection(&self) -> ChannelSelection {
        self.selection
    }

    /// Power limits and DFS.
    #[must_use]
    pub const fn limits(&self) -> BandLimits {
        self.limits
    }
}
