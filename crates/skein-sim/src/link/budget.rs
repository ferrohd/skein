// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The link budget of one direction of a link (ADR-101), the log-distance model ported from
//! Mininet-WiFi (ADR-049):
//!
//! ```text
//! path loss = FSPL(1 m, f) + 10·n·log10(max(d, 1 m) / 1 m),   FSPL(d, f) = 20·log10(4π·d·f / c)
//! received  = (P_tx + G_tx − L_tx) − (path loss + σ·z) + (G_rx − L_rx)
//! SNR       = received − NOISE_LEVEL, over 20 MHz (ADR-087), in whole dB
//! ```
//!
//! d is the 3-D distance between the antennas, f the frequency the link uses, n and σ the band's
//! propagation, z the link's shadowing draw. L is each node's declared feed loss in full: the 3-dB
//! cap of the TX power formula (05 §2.3) is a regulatory limit on what it counts, not a property of
//! the cable.

use std::f64::consts::PI;
use std::fmt;

use skein_common::regulatory::Khz;
use skein_common::units::{Db, Dbi, Dbm};

use crate::scenario::{Position, Propagation};

use super::shadowing::StandardNormal;

/// wmediumd's noise level (`NOISE_LEVEL`, `wmediumd.h` of the pinned fork). wmediumd hands hwsim a
/// frame's signal as SNR + this level, so the node's RSSI is the received power computed here.
pub const NOISE_LEVEL: Dbm = Dbm::from_whole(-91);
/// The speed of light in vacuum, m/s (exact, SI).
const SPEED_OF_LIGHT: f64 = 299_792_458.0;
/// The log-distance model's reference distance, metres (Mininet-WiFi's `ref_d`): the path loss
/// there is the free-space loss, and nearer antennas count as this far.
const REFERENCE_DISTANCE: f64 = 1.0;
/// Hundredths per decibel, as the units of `skein-common` hold them.
const HUNDREDTHS: f64 = 100.0;

/// One end of a link: where the node's antenna is, its gain, and its cable's loss.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Antenna {
    /// The antenna's place and height.
    pub position: Position,
    /// Its gain.
    pub gain: Dbi,
    /// The declared loss of the cable to it.
    pub feed_loss: Db,
}

/// A transmitting end: its antenna and the power at the card's port (05 §2.3's TX power).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transmitter {
    /// The antenna.
    pub antenna: Antenna,
    /// The TX power, total across chains (ADR-063).
    pub power: Dbm,
}

impl Transmitter {
    /// What it radiates: power + gain − cable loss.
    #[must_use]
    pub fn eirp(&self) -> Dbm {
        self.power + self.antenna.gain - self.antenna.feed_loss
    }
}

/// What a link's direction gets: the received power and the SNR wmediumd takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// The power at the receiver's card, to the hundredth of a dB.
    pub received: Dbm,
    /// The SNR over 20 MHz.
    pub snr: Snr,
}

/// The direction `tx` → `rx` of a link with shadowing draw `z`, at `frequency` through
/// `propagation`.
#[must_use]
pub fn budget(
    propagation: Propagation,
    frequency: Khz,
    tx: &Transmitter,
    rx: &Antenna,
    z: StandardNormal,
) -> Budget {
    let distance = distance(tx.antenna.position, rx.position);
    let attenuation = match propagation {
        Propagation::LogNormalShadowing {
            exponent,
            shadowing,
        } => path_loss(frequency, exponent.get(), distance) + shadowing.get() * z.get(),
    };
    // The receiver's net gain: its antenna's gain less its cable's loss.
    let rx_gain = rx
        .gain
        .hundredths()
        .saturating_sub(rx.feed_loss.hundredths());
    let received = decibels(tx.eirp().hundredths()) - attenuation + decibels(rx_gain);
    Budget {
        received: Dbm::from_hundredths(nearest(received * HUNDREDTHS)),
        snr: Snr(nearest(received - decibels(NOISE_LEVEL.hundredths()))),
    }
}

/// The log-distance path loss at `distance` metres, dB.
#[must_use]
pub fn path_loss(frequency: Khz, exponent: f64, distance: f64) -> f64 {
    let hertz = f64::from(frequency.as_khz()) * 1000.0;
    let reference = 20.0 * (4.0 * PI * REFERENCE_DISTANCE * hertz / SPEED_OF_LIGHT).log10();
    reference + 10.0 * exponent * (distance.max(REFERENCE_DISTANCE) / REFERENCE_DISTANCE).log10()
}

/// The 3-D distance between two antennas, metres, over flat ground.
#[must_use]
pub fn distance(a: Position, b: Position) -> f64 {
    let dx = a.point.x.get() - b.point.x.get();
    let dy = a.point.y.get() - b.point.y.get();
    let dh = a.height.get() - b.height.get();
    (dx * dx + dy * dy + dh * dh).sqrt()
}

/// A value in hundredths of a decibel as decibels.
fn decibels(hundredths: i32) -> f64 {
    f64::from(hundredths) / HUNDREDTHS
}

/// The whole number nearest to `value`, halves away from zero; saturates at the range of `i32`.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "rounded and clamped to the range of i32 first, so the cast is exact"
)]
pub(super) fn nearest(value: f64) -> i32 {
    value
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// An SNR over a 20-MHz noise bandwidth (ADR-087), in whole dB as wmediumd's updates take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Snr(i32);

impl Snr {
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
