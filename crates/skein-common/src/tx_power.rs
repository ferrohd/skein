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
//! `card_max` when the configuration is read; a ceiling below 0 dBm keeps the band down (A16).
//! [`TxCeiling::with_card_max`] adds the card's maximum from nl80211 and cannot fail. The arithmetic
//! is exact in hundredths of a dB ([`crate::units`]).

use std::fmt;
use std::str::FromStr;

use crate::name::{UnknownName, parse_name};
use crate::units::{Db, Dbi, Dbm};

/// The highest feed loss the formula counts (B15, ADR-060 item 6, 05 §2.2): an overstated loss
/// raises TX power one-for-one, so the cap bounds the possible EIRP excess to 3 dB.
pub const FEED_LOSS_CAP: Db = Db::from_whole(3);

/// Hundredths of a dBm (mBm) per dBm.
const MBM_PER_DBM: u32 = 100;

/// The power limits a profile sets on a band (05 §2.1); either may be absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PowerLimits {
    max_eirp: Option<Dbm>,
    max_conducted: Option<Dbm>,
}

impl PowerLimits {
    /// Limits from profile data (`maxEirpDbm`, `maxConductedDbm`).
    #[must_use]
    pub const fn new(max_eirp: Option<Dbm>, max_conducted: Option<Dbm>) -> Self {
        Self {
            max_eirp,
            max_conducted,
        }
    }

    /// The EIRP limit (`maxEirpDbm`), if the profile sets one.
    #[must_use]
    pub const fn max_eirp(self) -> Option<Dbm> {
        self.max_eirp
    }

    /// The conducted-power cap at the card port (`maxConductedDbm`), if the profile sets one.
    #[must_use]
    pub const fn max_conducted(self) -> Option<Dbm> {
        self.max_conducted
    }
}

/// A term of the formula. The order of the variants is the order reported when terms tie:
/// regulatory limits first, so the operator learns what cannot be raised (ADR-080).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Limit {
    /// `max_EIRP − antenna_gain + feed_loss`.
    MaxEirp,
    /// The profile's conducted-power cap.
    MaxConducted,
    /// The highest power the card allows on the channel.
    CardMax,
    /// `tx_power_dbm` in `node.toml`.
    Requested,
}

impl Limit {
    /// Every term in tie order; with [`Self::as_str`] the only list of text forms.
    pub const ALL: [Self; 4] = [
        Self::MaxEirp,
        Self::MaxConducted,
        Self::CardMax,
        Self::Requested,
    ];

    /// The text form, e.g. a metrics label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MaxEirp => "max-eirp",
            Self::MaxConducted => "max-conducted",
            Self::CardMax => "card-max",
            Self::Requested => "requested",
        }
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Limit {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("TX power limit", &Self::ALL, Self::as_str, s)
    }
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
    pub const fn from_mbm_floor(mbm: u32) -> Self {
        let dbm = mbm / MBM_PER_DBM;
        if dbm > u8::MAX as u32 {
            Self(u8::MAX)
        } else {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "checked against u8::MAX above"
            )]
            Self(dbm as u8)
        }
    }

    /// The level in dBm.
    #[must_use]
    pub const fn dbm(self) -> u8 {
        self.0
    }

    /// The level in mBm, as nl80211 takes it (`NL80211_ATTR_WIPHY_TX_POWER_LEVEL`).
    #[must_use]
    pub const fn mbm(self) -> u32 {
        self.0 as u32 * MBM_PER_DBM
    }

    /// The level as a power.
    #[must_use]
    pub const fn power(self) -> Dbm {
        Dbm::from_whole(self.0 as i16)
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
/// # Errors
/// [`BelowMinimum`] when the smallest term is below 0 dBm (A16): a negative request, or an antenna
/// gain above the EIRP limit plus the counted feed loss.
pub fn ceiling(
    limits: PowerLimits,
    gain: Dbi,
    feed_loss: Db,
    request: Option<Dbm>,
) -> Result<TxCeiling, BelowMinimum> {
    let feed_loss = feed_loss.min(FEED_LOSS_CAP);
    let terms = [
        limits.max_eirp.map(|eirp| Term {
            power: eirp - gain + feed_loss,
            limit: Limit::MaxEirp,
        }),
        limits.max_conducted.map(|power| Term {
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
        let binding = self.bound.map_or(card, |bound| bound.min(card));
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
