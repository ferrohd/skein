// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The TX power formula (05 §2.3, ADR-063, ADR-080), per band:
//!
//! ```text
//! tx_total = min(requested, card_max, max_conducted, max_EIRP − antenna_gain + min(feed_loss, 3 dB))
//! ```
//!
//! A missing term is ignored. The result is rounded down to a whole dBm, the only values mac80211
//! sets, and it is the total across TX chains (ADR-063). [`ceiling`] applies every term except
//! `card_max` when the configuration is read, to antenna data that passed A6 ([`Antenna`]); a
//! ceiling below 0 dBm keeps the band down (A16). [`TxCeiling::with_card_max`] adds the card's
//! maximum from nl80211 and cannot fail. The arithmetic is exact in hundredths of a dB
//! ([`crate::units`]).

use std::fmt;

use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use crate::name::{TextForm, UnknownName};
use crate::units::{Db, Dbi, Dbm};

/// The highest feed loss the formula counts (B15, ADR-060 item 6, 05 §2.2): an overstated loss
/// raises TX power one-for-one, so the cap bounds the possible EIRP excess to 3 dB.
pub const FEED_LOSS_CAP: Db = Db::from_whole(3);

/// Lowest antenna gain A6 accepts (05 §4).
const A6_MIN_GAIN: Dbi = Dbi::ZERO;
/// Lowest feed loss A6 accepts (05 §4; the formula counts at most 3 dB, ADR-060).
const A6_MIN_FEED_LOSS: Db = Db::ZERO;

/// Hundredths of a dBm (mBm) per dBm.
const MBM_PER_DBM: u32 = 100;

/// A band's EIRP limit (`maxEirpDbm`, 05 §2.1): the name of the first argument of
/// [`PowerLimits::new`], so the two limits cannot be swapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaxEirp(pub Dbm);

/// A band's conducted-power cap at the card port (`maxConductedDbm`, 05 §2.1): the name of the
/// second argument of [`PowerLimits::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaxConducted(pub Dbm);

/// The power limits a profile sets on a band (05 §2.1); either may be absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PowerLimits {
    max_eirp: Option<MaxEirp>,
    max_conducted: Option<MaxConducted>,
}

impl PowerLimits {
    /// Limits from profile data (`maxEirpDbm`, `maxConductedDbm`). Each limit is named by its type,
    /// so a conducted cap passed as the EIRP limit does not compile:
    ///
    /// ```compile_fail,E0308
    /// use skein_common::tx_power::{MaxConducted, PowerLimits};
    /// use skein_common::units::Dbm;
    /// let limits = PowerLimits::new(Some(MaxConducted(Dbm::from_whole(30))), None);
    /// ```
    #[must_use]
    pub const fn new(max_eirp: Option<MaxEirp>, max_conducted: Option<MaxConducted>) -> Self {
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

/// Which antenna value fails A6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AntennaFault {
    /// `antenna_gain_dbi` < 0.
    NegativeGain,
    /// `feed_loss_db` < 0.
    NegativeFeedLoss,
    /// Both.
    NegativeGainAndFeedLoss,
}

/// A band's antenna data that passed A6 (05 §4): antenna gain and feed loss both at least 0. Only
/// A6, [`Antenna::new`], builds one, so [`ceiling`] never sees a negative gain, which would raise the
/// TX power. Feed loss above 3 dB is kept as declared; the formula counts at most
/// [`FEED_LOSS_CAP`] (ADR-060).
///
/// The fields are private, so antenna data that skipped A6 cannot be written as a literal outside
/// the crate:
///
/// ```compile_fail,E0451
/// use skein_common::tx_power::Antenna;
/// use skein_common::units::{Db, Dbi};
/// let antenna = Antenna { gain: Dbi::from_whole(-3), feed_loss: Db::ZERO };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Antenna {
    gain: Dbi,
    feed_loss: Db,
}

impl Antenna {
    /// A6 (05 §4): `antenna_gain_dbi` ≥ 0 and `feed_loss_db` ≥ 0.
    ///
    /// # Errors
    /// [`AntennaFault`] naming the negative value, or both.
    pub fn new(gain: Dbi, feed_loss: Db) -> Result<Self, AntennaFault> {
        let negative_gain = gain < A6_MIN_GAIN;
        let negative_loss = feed_loss < A6_MIN_FEED_LOSS;
        match (negative_gain, negative_loss) {
            (true, true) => Err(AntennaFault::NegativeGainAndFeedLoss),
            (true, false) => Err(AntennaFault::NegativeGain),
            (false, true) => Err(AntennaFault::NegativeFeedLoss),
            (false, false) => Ok(Self { gain, feed_loss }),
        }
    }

    /// Antenna gain (≥ 0).
    #[must_use]
    pub const fn gain(self) -> Dbi {
        self.gain
    }

    /// Feed-line loss as declared (≥ 0); the formula counts at most [`FEED_LOSS_CAP`].
    #[must_use]
    pub const fn feed_loss(self) -> Db {
        self.feed_loss
    }
}

/// A term of the formula. The order of the variants is the order reported when terms tie:
/// regulatory limits first, so the operator learns what cannot be raised (ADR-080). The text form
/// is e.g. a metrics label.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum Limit {
    /// `max_EIRP − antenna_gain + feed_loss`.
    #[strum(to_string = "max-eirp")]
    MaxEirp,
    /// The profile's conducted-power cap.
    #[strum(to_string = "max-conducted")]
    MaxConducted,
    /// The highest power the card allows on the channel.
    #[strum(to_string = "card-max")]
    CardMax,
    /// `tx_power_dbm` in `node.toml`.
    #[strum(to_string = "requested")]
    Requested,
}

impl TextForm for Limit {
    const WHAT: &'static str = "TX power limit";
}

/// The power a term allows and which term it is. The derived order is the formula's: lower power
/// first, ties broken by [`Limit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Term {
    power: Dbm,
    limit: Limit,
}

impl Term {
    /// The power the term allows, exact.
    #[must_use]
    pub const fn power(self) -> Dbm {
        self.power
    }

    /// Which term it is.
    #[must_use]
    pub const fn limit(self) -> Limit {
        self.limit
    }
}

/// A TX power mac80211 can set: a whole, non-negative dBm. `ieee80211_set_tx_power`
/// (net/mac80211/cfg.c) refuses negative and fractional values (ADR-080).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TxLevel(u8);

impl TxLevel {
    /// The level `dbm` dBm.
    #[must_use]
    pub const fn from_dbm(dbm: u8) -> Self {
        Self(dbm)
    }

    /// The highest level at or below `mbm` hundredths of a dBm, e.g. a channel's maximum from
    /// nl80211 (`NL80211_FREQUENCY_ATTR_MAX_TX_POWER`); saturates at 255 dBm.
    #[must_use]
    pub fn from_mbm_floor(mbm: u32) -> Self {
        Self(u8::try_from(mbm / MBM_PER_DBM).unwrap_or(u8::MAX))
    }

    /// The level in dBm.
    #[must_use]
    pub const fn dbm(self) -> u8 {
        self.0
    }

    /// The level in mBm, as nl80211 takes it (`NL80211_ATTR_WIPHY_TX_POWER_LEVEL`).
    #[must_use]
    pub fn mbm(self) -> u32 {
        // At most 255 × 100.
        u32::from(self.0).saturating_mul(MBM_PER_DBM)
    }

    /// The level as a power.
    #[must_use]
    pub fn power(self) -> Dbm {
        Dbm::from_whole(i16::from(self.0))
    }
}

impl fmt::Display for TxLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dBm", self.0)
    }
}

/// The formula gives less than 0 dBm, which mac80211 cannot set: the band stays down (A16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BelowMinimum(Term);

impl BelowMinimum {
    /// The term that falls below 0 dBm (the smallest one).
    #[must_use]
    pub const fn term(self) -> Term {
        self.0
    }
}

/// A term whose power is at least 0 dBm, in hundredths of a dBm; ordered like [`Term`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Settable {
    mbm: u32,
    limit: Limit,
}

/// What a band may use before the card's maximum is known: the formula without `card_max`. Only
/// [`ceiling`] builds it, so its bound is never below 0 dBm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TxCeiling {
    bound: Option<Settable>,
    gain: Dbi,
    feed_loss: Db,
}

/// The formula without `card_max` (05 §2.3) for a band whose antenna data passed A6.
///
/// # Examples
/// The worked example of 05 §2.3: `etsi` `mesh24` (20 dBm EIRP), 5 dBi, no feed loss, a 23 dBm
/// card.
///
/// ```
/// use skein_common::tx_power::{Antenna, MaxEirp, PowerLimits, TxLevel, ceiling};
/// use skein_common::units::{Db, Dbi, Dbm};
///
/// let limits = PowerLimits::new(Some(MaxEirp(Dbm::from_whole(20))), None);
/// let antenna = Antenna::new(Dbi::from_whole(5), Db::ZERO).expect("passes A6");
/// let ceiling = ceiling(limits, antenna, None).expect("at least 0 dBm");
/// assert_eq!(ceiling.with_card_max(TxLevel::from_dbm(23)).level(), TxLevel::from_dbm(15));
/// ```
///
/// # Errors
/// [`BelowMinimum`] when the smallest term is below 0 dBm (A16): a negative request, or an antenna
/// gain above the EIRP limit plus the counted feed loss.
pub fn ceiling(
    limits: PowerLimits,
    antenna: Antenna,
    request: Option<Dbm>,
) -> Result<TxCeiling, BelowMinimum> {
    let gain = antenna.gain;
    let feed_loss = antenna.feed_loss.min(FEED_LOSS_CAP);
    let terms = [
        limits.max_eirp().map(|eirp| Term {
            power: eirp - gain + feed_loss,
            limit: Limit::MaxEirp,
        }),
        limits.max_conducted().map(|power| Term {
            power,
            limit: Limit::MaxConducted,
        }),
        request.map(|power| Term {
            power,
            limit: Limit::Requested,
        }),
    ];
    let bound = match terms.into_iter().flatten().min() {
        None => None,
        Some(term) => match u32::try_from(term.power.hundredths()) {
            Ok(mbm) => Some(Settable {
                mbm,
                limit: term.limit,
            }),
            Err(_) => return Err(BelowMinimum(term)),
        },
    };
    Ok(TxCeiling {
        bound,
        gain,
        feed_loss,
    })
}

impl TxCeiling {
    /// The smallest term other than the card's maximum; `None` when the band has none (e.g.
    /// `ham-us` `mesh5` without a request, 05 §6.2).
    #[must_use]
    pub fn bound(&self) -> Option<Term> {
        self.bound.map(|bound| Term {
            // Never saturates: the value came from an i32.
            power: Dbm::from_hundredths(i32::try_from(bound.mbm).unwrap_or(i32::MAX)),
            limit: bound.limit,
        })
    }

    /// The antenna gain the formula used.
    #[must_use]
    pub const fn gain(&self) -> Dbi {
        self.gain
    }

    /// The feed loss the formula counts: the declared one, at most [`FEED_LOSS_CAP`].
    #[must_use]
    pub const fn feed_loss(&self) -> Db {
        self.feed_loss
    }

    /// The TX power with the card's maximum on the channel, rounded down to a whole dBm.
    #[must_use]
    pub fn with_card_max(&self, card_max: TxLevel) -> TxPower {
        let card = Settable {
            mbm: card_max.mbm(),
            limit: Limit::CardMax,
        };
        self.power(self.bound.map_or(card, |bound| bound.min(card)))
    }

    /// The TX power while the card's maximum is not known, as where there is no radio
    /// (`skein-sim check`): the other terms alone, rounded down to a whole dBm. `None` when the
    /// card's maximum would be the only term ([`Self::bound`] is `None`).
    #[must_use]
    pub fn without_card_max(&self) -> Option<TxPower> {
        self.bound.map(|bound| self.power(bound))
    }

    fn power(&self, binding: Settable) -> TxPower {
        let level = TxLevel::from_mbm_floor(binding.mbm);
        TxPower {
            level,
            limit: binding.limit,
            eirp: level.power() + self.gain - self.feed_loss,
            feed_loss: self.feed_loss,
        }
    }
}

/// The TX power of a band and how it came about; `skein-radiod` publishes it (05 §2.3, §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TxPower {
    level: TxLevel,
    limit: Limit,
    eirp: Dbm,
    feed_loss: Db,
}

impl TxPower {
    /// The power to set: total across chains (ADR-063).
    #[must_use]
    pub const fn level(&self) -> TxLevel {
        self.level
    }

    /// The term that limited it.
    #[must_use]
    pub const fn limit(&self) -> Limit {
        self.limit
    }

    /// The estimated EIRP: level + antenna gain − counted feed loss.
    #[must_use]
    pub const fn eirp_estimate(&self) -> Dbm {
        self.eirp
    }

    /// The feed loss the formula counted.
    #[must_use]
    pub const fn feed_loss(&self) -> Db {
        self.feed_loss
    }
}

#[cfg(test)]
mod tests;
