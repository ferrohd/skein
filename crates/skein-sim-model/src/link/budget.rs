// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The link budget of one direction of a link (ADR-101), the log-distance model ported from
//! Mininet-WiFi (ADR-049):
//!
//! ```text
//! path loss = FSPL(1 m, f) + 10·n·log10(max(d, 1 m) / 1 m),   FSPL(d, f) = 20·log10(4π·d·f / c)
//! received  = (P_tx + G_tx − L_tx) − (path loss + σ·z + A) + (G_rx − L_rx)
//! SNR       = received − (NOISE_LEVEL ⊕ I), over 20 MHz (ADR-087), in whole dB
//! ```
//!
//! d is the 3-D distance between the antennas, f the frequency the link uses, n and σ the band's
//! propagation, z the link's shadowing draw. L is each node's declared feed loss in full: the 3-dB
//! cap of the TX power formula (05 §2.3) is a regulatory limit on what it counts, not a property of
//! the cable. A budget whose arithmetic overflows to no finite number is [`NotFinite`], not a
//! made-up power.
//!
//! The scenario's events add to it ([`Impairment`], ADR-107): a degraded link's attenuation A, and
//! a jammer's power I at the receiver, which adds to the noise as powers add (⊕: the sum in mW, in
//! dBm). Without them, A is 0 dB and the noise wmediumd's level alone.

use std::f64::consts::PI;
use std::fmt;

use skein_common::radio::Khz;
use skein_common::units::{Db, Dbi, Dbm};
use thiserror::Error;

use super::shadowing::StandardNormal;
use crate::geo::Position;
use crate::propagation::Propagation;
use crate::units::{Attenuation, Distance, PathLossExponent};

/// wmediumd's noise level (`NOISE_LEVEL`, `wmediumd.h` of the pinned fork). wmediumd hands hwsim a
/// frame's signal as SNR + this level, so the node's RSSI is [`Budget::rssi`].
pub(crate) const NOISE_LEVEL: Dbm = Dbm::from_whole(-91);
/// The speed of light in vacuum, m/s (exact, SI).
const SPEED_OF_LIGHT: f64 = 299_792_458.0;
/// The log-distance model's reference distance, metres (Mininet-WiFi's `ref_d`): the path loss
/// there is the free-space loss, and nearer antennas count as this far.
const REFERENCE_DISTANCE: f64 = 1.0;
/// Hundredths per decibel, as the units of `skein-common` hold them.
const HUNDREDTHS: f64 = 100.0;

/// One end of a link: where the node's antenna is, its gain, and its cable's loss.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Antenna {
    /// The antenna's place and height.
    pub(crate) position: Position,
    /// Its gain.
    pub(crate) gain: Dbi,
    /// The declared loss of the cable to it.
    pub(crate) feed_loss: Db,
}

/// A transmitting end: its antenna and the power at the card's port (05 §2.3's TX power).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Transmitter {
    /// The antenna.
    pub(crate) antenna: Antenna,
    /// The TX power, total across chains (ADR-063).
    pub(crate) power: Dbm,
}

impl Transmitter {
    /// What it radiates: power + gain − cable loss.
    #[must_use]
    pub(crate) fn eirp(&self) -> Dbm {
        self.power + self.antenna.gain - self.antenna.feed_loss
    }
}

/// What the scenario's events add to one direction of a link (ADR-107).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Impairment {
    /// What a link event does to both of the link's directions, if anything but a cut.
    pub(crate) link: Option<LinkImpairment>,
    /// A jammer's power at the receiver over 20 MHz, which adds to the noise.
    pub(crate) interference: Option<Dbm>,
}

/// What a link event other than a cut does to both directions of a link: one at a time, as a
/// degraded link does not turn gray nor a gray one degraded (ADR-204).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkImpairment {
    /// More loss on the path: the degradation's attenuation (`link_degrade`).
    Degraded(Attenuation),
    /// Gray: the SNR kept, every unicast data frame lost (`link_gray`, ADR-204).
    Gray,
}

/// What one direction of a link does with its unicast data frames (ADR-204).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnicastData {
    /// Each try gets through as the link's SNR gives it.
    Carried,
    /// Every try is lost, never acknowledged: a gray link, whose broadcasts, unicast management
    /// and control frames still get through as its SNR gives them.
    Lost,
}

/// What a link's direction gets: the received power and the SNR wmediumd takes, each rounded
/// from the same unrounded value (ADR-101), and what the events added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    received: Dbm,
    snr: Snr,
    impairment: Impairment,
}

impl Budget {
    /// What the scenario's events added to it.
    #[must_use]
    pub(crate) const fn impairment(&self) -> Impairment {
        self.impairment
    }

    /// The power at the receiver's card, to the hundredth of a dB.
    #[must_use]
    pub(crate) const fn received(&self) -> Dbm {
        self.received
    }

    /// The SNR over 20 MHz, in whole dB, as wmediumd takes it: with a jammer, the signal over the
    /// noise and the interference.
    #[must_use]
    pub const fn snr(&self) -> Snr {
        self.snr
    }

    /// What the direction does with its unicast data frames: a gray link loses them, whatever its
    /// SNR (ADR-204).
    #[must_use]
    pub const fn unicast_data(&self) -> UnicastData {
        match self.impairment.link {
            Some(LinkImpairment::Gray) => UnicastData::Lost,
            Some(LinkImpairment::Degraded(_)) | None => UnicastData::Carried,
        }
    }

    /// The RSSI the node's radio reports, in whole dBm: the SNR + `NOISE_LEVEL`, as wmediumd
    /// hands it to hwsim. This, not the received power, is what `mesh_rssi_threshold` compares
    /// (04 §4.1). A jammer lowers it with the SNR, which a real radio's RSSI would not show:
    /// wmediumd has a single number per link (ADR-107).
    #[must_use]
    pub fn rssi(&self) -> Dbm {
        NOISE_LEVEL + Db::from_hundredths(self.snr.0.saturating_mul(100))
    }
}

/// A link budget that is not a finite number: inputs in range whose arithmetic overflows, such as
/// a path-loss exponent near the largest `f64` or coordinates far beyond any map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the link budget is not a finite number")]
pub(crate) struct NotFinite;

/// The direction `tx` → `rx` of a link with shadowing draw `z`, at `frequency` through
/// `propagation`, with what the scenario's events add to it.
///
/// # Errors
/// [`NotFinite`] when the distance, the path loss or the received power is not a finite number.
pub(crate) fn budget(
    propagation: Propagation,
    frequency: Khz,
    tx: &Transmitter,
    rx: &Antenna,
    z: StandardNormal,
    impairment: Impairment,
) -> Result<Budget, NotFinite> {
    let distance = distance(tx.antenna.position, rx.position).ok_or(NotFinite)?;
    let attenuation = match propagation {
        Propagation::LogNormalShadowing {
            exponent,
            shadowing,
        } => path_loss(frequency, exponent, distance) + shadowing.get() * z.get(),
    } + match impairment.link {
        Some(LinkImpairment::Degraded(a)) => decibels(a.get().hundredths()),
        Some(LinkImpairment::Gray) | None => 0.0,
    };
    // The receiver's net gain: its antenna's gain less its cable's loss.
    let rx_gain = rx.gain - rx.feed_loss;
    let received = decibels(tx.eirp().hundredths()) - attenuation + decibels(rx_gain.hundredths());
    let noise = decibels(NOISE_LEVEL.hundredths());
    let noise = impairment
        .interference
        .map_or(noise, |i| power_sum(noise, decibels(i.hundredths())));
    Ok(Budget {
        received: Dbm::from_hundredths(nearest(received * HUNDREDTHS).ok_or(NotFinite)?),
        snr: Snr(nearest(received - noise).ok_or(NotFinite)?),
        impairment,
    })
}

/// The sum of two powers in dBm, as powers add: 10·log10(10^(a/10) + 10^(b/10)), computed from
/// the larger so that neither overflows.
#[must_use]
pub(crate) fn power_sum(a: f64, b: f64) -> f64 {
    let (high, low) = if a >= b { (a, b) } else { (b, a) };
    high + 10.0 * (10.0_f64.powf((low - high) / 10.0)).ln_1p() / std::f64::consts::LN_10
}

/// The log-distance path loss at `distance`, dB. Never NaN: the distance term is finite, and
/// the exponent multiplies it last, so a huge exponent gives at most an infinite loss.
#[must_use]
pub(crate) fn path_loss(frequency: Khz, exponent: PathLossExponent, distance: Distance) -> f64 {
    let hertz = f64::from(frequency.as_khz()) * 1000.0;
    let reference = 20.0 * (4.0 * PI * REFERENCE_DISTANCE * hertz / SPEED_OF_LIGHT).log10();
    let decades = (distance.get().max(REFERENCE_DISTANCE) / REFERENCE_DISTANCE).log10();
    reference + exponent.get() * (10.0 * decades)
}

/// The 3-D distance between two antennas over flat ground; `None` when it is beyond any finite
/// number of metres.
#[must_use]
pub(crate) fn distance(a: Position, b: Position) -> Option<Distance> {
    let dx = a.point.x.get() - b.point.x.get();
    let dy = a.point.y.get() - b.point.y.get();
    let dh = a.height.get() - b.height.get();
    // `sqrt` is correctly rounded on every platform; `hypot` comes from the platform's libm.
    Distance::try_from((dx * dx + dy * dy + dh * dh).sqrt()).ok()
}

/// A value in hundredths of a decibel as decibels.
fn decibels(hundredths: i32) -> f64 {
    f64::from(hundredths) / HUNDREDTHS
}

/// The whole number nearest to `value`, halves away from zero, saturating at the range of `i32`;
/// `None` when `value` is not finite.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "finite, rounded and clamped to the range of i32 first, so the cast is exact"
)]
pub(super) fn nearest(value: f64) -> Option<i32> {
    value.is_finite().then(|| {
        value
            .round()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    })
}

/// An SNR over a 20-MHz noise bandwidth (ADR-087), in whole dB as wmediumd's updates take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Snr(i32);

impl Snr {
    /// An SNR of `db` dB: any whole number, as wmediumd takes it, so every value is valid.
    #[must_use]
    pub const fn from_db(db: i32) -> Self {
        Self(db)
    }

    /// The SNR in dB.
    #[must_use]
    pub const fn db(self) -> i32 {
        self.0
    }
}

impl fmt::Display for Snr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dB", self.0)
    }
}

#[cfg(test)]
mod testing;
