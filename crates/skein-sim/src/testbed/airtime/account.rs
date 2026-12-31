// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A frame's airtime, and the run's seconds (ADR-112).
//!
//! A frame keeps the medium for each try at each of its rates, a PPDU of its length and the 4-byte
//! FCS the kernel's frame lacks; a management or data frame to one station that was acknowledged
//! also for a SIFS and the ACK, at the response rate of its last try ([`Rate::response`]). Medium
//! access (AIFS, backoff) is not counted: it is no transmission. wmediumd's TXTIME of each try,
//! which leaves the FCS out, is checked against this one.
//!
//! A frame counts in the second of the run it starts in. A second is written once it is
//! [`LAG`] past: a record comes when wmediumd queues its frame, at or before its start. A record
//! after that counts as missed in the second being written. The records wmediumd lost count as
//! missed with the next record of their band: their frequency's, as wmediumd counts them, not
//! their radio's ([`Lost`](super::record::Lost)). When the run stops, its seconds end with the
//! one [`LAG`] after the stop falls in; a frame after them counts as missed too
//! ([`Seconds::rest`]).

use std::collections::BTreeMap;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::regulatory::Band;
use strum::VariantArray as _;

use super::frame::{Addressing, Category, Frame, Kind, Share};
use super::phy::{ACK_LENGTH, BasicRates, Rate, sifs};
use super::record::{Outcome, Transmission};
use super::units::{Octets, RunSecond};

/// How long after its end a second is written.
pub(crate) const LAG: Duration = Duration::from_secs(2);
/// The FCS an MPDU carries on the air (9.2.4.8).
const FCS: Octets = Octets::new(4);

/// What a frame cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Airtime {
    /// Its tries.
    pub(crate) tries: u64,
    /// The time it kept the medium.
    pub(crate) time: Duration,
    /// Its first rate whose TXTIME is not wmediumd's, if one is not.
    pub(crate) mismatch: Option<Mismatch>,
}

/// A rate whose TXTIME here is not wmediumd's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "{rate} for {} bytes: {} µs here, {} µs in wmediumd",
    length.get(),
    ours.as_micros(),
    wmediumd.as_micros()
)]
pub(crate) struct Mismatch {
    /// The rate.
    pub(crate) rate: Rate,
    /// The frame's length, without FCS.
    pub(crate) length: Octets,
    /// This TXTIME.
    pub(crate) ours: Duration,
    /// wmediumd's.
    pub(crate) wmediumd: Duration,
}

/// The airtime of `frame`, sent as `transmission` says, in a BSS whose basic rates are `basic`.
#[must_use]
pub(crate) fn airtime(
    transmission: &Transmission<'_>,
    frame: Frame<'_>,
    basic: &BasicRates,
) -> Airtime {
    let length = transmission.length();
    let on_air = length.saturating_add(FCS);
    let mut cost = Airtime {
        tries: 0,
        time: Duration::ZERO,
        mismatch: None,
    };
    for attempt in transmission.attempts() {
        let tries = attempt.tries().get();
        cost.tries = cost.tries.saturating_add(u64::from(tries));
        let ppdu = attempt.rate().txtime(on_air);
        cost.time = cost
            .time
            .saturating_add(ppdu.saturating_mul(u32::from(tries)));
        let ours = attempt.rate().txtime(length);
        if ours != attempt.txtime() && cost.mismatch.is_none() {
            cost.mismatch = Some(Mismatch {
                rate: attempt.rate(),
                length,
                ours,
                wmediumd: attempt.txtime(),
            });
        }
    }
    // wmediumd marks every frame to a group acknowledged, which no station acknowledges; a control
    // frame is answered otherwise, if at all.
    match (frame.kind, frame.addressing, transmission.outcome()) {
        (
            Kind::Management(_) | Kind::NoData | Kind::Data(_) | Kind::Unreadable(_),
            Addressing::Individual,
            Outcome::Acknowledged,
        ) => {
            let ack = transmission.attempts().last().rate().response(basic);
            cost.time = cost
                .time
                .saturating_add(sifs(ack.spectrum()))
                .saturating_add(ack.txtime(ACK_LENGTH));
        }
        (Kind::Control | Kind::Extension, _, _)
        | (_, Addressing::Group, _)
        | (_, _, Outcome::NoAck | Outcome::Unacknowledged) => {}
    }
    cost
}

/// The airtime of one band, node and category in a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Totals {
    /// Frames.
    pub(crate) frames: u64,
    /// Their tries.
    pub(crate) tries: u64,
    /// Their lengths, without FCS.
    pub(crate) bytes: Octets,
    /// Their airtime.
    pub(crate) time: Duration,
}

/// A band in a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Channel {
    /// Frames.
    pub(crate) frames: u64,
    /// Their airtime: the time the medium was busy.
    pub(crate) busy: Duration,
    /// The airtime of control traffic (REQ-NET-06).
    pub(crate) control: Duration,
    /// The airtime of batman-adv's floods.
    pub(crate) flood: Duration,
    /// Frames not accounted: lost by wmediumd, or late.
    pub(crate) missed: u64,
}

/// What a second's rows say.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Second {
    /// Per band, transmitting node (`None`: an address no node has) and category.
    pub(crate) airtime: BTreeMap<(Band, Option<NodeId>, Category), Totals>,
    /// Per band, every band.
    pub(crate) channels: BTreeMap<Band, Channel>,
}

impl Second {
    fn channel(&mut self, band: Band) -> &mut Channel {
        self.channels.entry(band).or_default()
    }
}

/// The run's seconds not written yet.
#[derive(Debug)]
pub(crate) struct Seconds {
    /// The run's t = 0 on `CLOCK_MONOTONIC`.
    start: Duration,
    /// Seconds before this one are written.
    next: RunSecond,
    open: BTreeMap<RunSecond, Second>,
}

impl Seconds {
    /// None yet, of a run whose t = 0 is `start` on `CLOCK_MONOTONIC`.
    #[must_use]
    pub(crate) const fn new(start: Duration) -> Self {
        Self {
            start,
            next: RunSecond::FIRST,
            open: BTreeMap::new(),
        }
    }

    /// Counts `transmission`, of `category`, which cost `airtime`; a frame from before t = 0 is
    /// not the run's.
    pub(crate) fn add(
        &mut self,
        transmission: &Transmission<'_>,
        node: Option<NodeId>,
        category: Category,
        airtime: Airtime,
    ) {
        let Some(at) = transmission.start().checked_sub(self.start) else {
            return;
        };
        let second = RunSecond::of(at);
        if second < self.next {
            // Late: its second is written.
            self.miss(transmission);
            return;
        }
        let band = transmission.band();
        let lost = transmission.lost();
        let open = self.open.entry(second).or_default();
        let totals = open.airtime.entry((band, node, category)).or_default();
        totals.frames = totals.frames.saturating_add(1);
        totals.tries = totals.tries.saturating_add(airtime.tries);
        totals.bytes = totals.bytes.saturating_add(transmission.length());
        totals.time = totals.time.saturating_add(airtime.time);
        let channel = open.channel(band);
        channel.frames = channel.frames.saturating_add(1);
        channel.busy = channel.busy.saturating_add(airtime.time);
        match category.share() {
            Share::Control => channel.control = channel.control.saturating_add(airtime.time),
            Share::Flood => channel.flood = channel.flood.saturating_add(airtime.time),
            Share::Rest => {}
        }
        let lost_on = open.channel(lost.band);
        lost_on.missed = lost_on.missed.saturating_add(u64::from(lost.records));
    }

    /// Counts the frame of `transmission`, on its band, and the records lost before it, on
    /// theirs, as missed in the next second to be written.
    pub(crate) fn miss(&mut self, transmission: &Transmission<'_>) {
        let lost = transmission.lost();
        self.missed(transmission.band(), 1);
        self.missed(lost.band, u64::from(lost.records));
    }

    /// Counts `frames` of `band` as missed, in the next second to be written.
    fn missed(&mut self, band: Band, frames: u64) {
        if frames == 0 {
            return;
        }
        let channel = self.open.entry(self.next).or_default().channel(band);
        channel.missed = channel.missed.saturating_add(frames);
    }

    /// The seconds that ended [`LAG`] or more before `now` (run time), in order, each with a row
    /// for every band; they are written.
    pub(crate) fn ready(&mut self, now: Duration) -> Vec<(RunSecond, Second)> {
        self.take_before(RunSecond::of(now.saturating_sub(LAG)))
    }

    /// The run's seconds not written yet, up to the last one with a frame, in order, each with a
    /// row for every band, the run having stopped at `now` (run time); they are written.
    ///
    /// The run's seconds end with the one that holds the instant [`LAG`] after the stop. A later
    /// second is not the run's (#296, owner decision of 2026-12-24). Its frames, and the records
    /// lost before them, count as missed in the next second to be written, as a late frame's do.
    /// So a record dated far ahead adds no second.
    pub(crate) fn rest(&mut self, now: Duration) -> Vec<(RunSecond, Second)> {
        // The next second to be written, which they count in, stays the run's.
        let after = RunSecond::of(now.saturating_add(LAG)).max(self.next).next();
        for second in self.open.split_off(&after).into_values() {
            for (band, channel) in second.channels {
                self.missed(band, channel.frames.saturating_add(channel.missed));
            }
        }
        let end = self
            .open
            .last_key_value()
            .map_or(self.next, |(&last, _)| last.next());
        self.take_before(end)
    }

    /// The frames counted and missed in the seconds not written, every band's.
    #[cfg(test)]
    pub(crate) fn counted(&self) -> (u64, u64) {
        self.open
            .values()
            .flat_map(|second| second.channels.values())
            .fold((0, 0), |(frames, missed), channel| {
                (
                    frames.saturating_add(channel.frames),
                    missed.saturating_add(channel.missed),
                )
            })
    }

    fn take_before(&mut self, end: RunSecond) -> Vec<(RunSecond, Second)> {
        let first = self.next;
        self.next = end.max(first);
        first
            .up_to(end)
            .map(|at| {
                let mut second = self.open.remove(&at).unwrap_or_default();
                for &band in Band::VARIANTS {
                    second.channel(band);
                }
                (at, second)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
