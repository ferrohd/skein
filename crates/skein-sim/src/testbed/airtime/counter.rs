// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The airtime's pure part (ADR-112, ADR-113, ADR-175): wmediumd's records in; the run's seconds,
//! the records' problems and a status out, as data. It reads no clock, socket or file, and logs
//! nothing. The loop ([`super::watch`]) hands it each record with the run's time it came at, makes
//! the read of a radio's keys it asks for through the keys' port and hands it the read's result,
//! ticks it every period, writes the seconds and logs the problems it hands out, and stops it.
//!
//! - [`AirtimeCore::record`] counts a record's frame, or its problem; or, for a data frame whose
//!   transmitter's keys are read first, asks for the read ([`Recorded::Read`]), whose result
//!   [`AirtimeCore::answer`] decides the frame with, before the next record.
//! - [`AirtimeCore::tick`] hands out the seconds ready to be written and, every
//!   [`PROBLEMS_LOGGED_EVERY`] ticks, the problems counted since it last did.
//! - [`AirtimeCore::stop`] hands out the rest of the run's seconds, the problems left and the
//!   status.
//! - [`AirtimeCore::status`]: the records received, and how often each reason decided whether to
//!   read a radio's keys again ([`Rereads`]).

use std::collections::BTreeMap;
use std::time::Duration;

use thiserror::Error;

use super::account::{self, Mismatch, Second, Seconds};
use super::debugfs::KeysError;
use super::frame::{self, Addressing, Category, Frame, Kind, NoDataHeader, ShortFrame};
use super::keys::{Decided, InstalledKey, KeyRing, KeysRequest, Opening, Rereads, Unopened};
use super::payload;
use super::phy::BasicRates;
use super::record::{RecordError, Transmission};
use super::units::RunSecond;
use crate::testbed::plan::Radio;
use crate::testbed::recorder::{Counted, Tally};

/// How often the problems are handed out to be logged, in ticks: once a minute, at the loop's tick
/// a second (ADR-112 item 7).
pub(crate) const PROBLEMS_LOGGED_EVERY: u32 = 60;

/// Each radio's basic rates: those its ACKs go at.
pub(crate) type BasicRatesOf = BTreeMap<Radio, BasicRates>;

/// The run's airtime, as it is counted from wmediumd's records.
#[derive(Debug)]
pub(crate) struct AirtimeCore {
    /// Each radio's basic rates.
    basic: BasicRatesOf,
    /// The radios' keys as last read.
    ring: KeyRing,
    /// The seconds not handed out yet.
    seconds: Seconds,
    /// The problems since they were last handed out.
    problems: Tally<Problem>,
    /// The ticks since then.
    ticks: u32,
    /// The records received.
    records: u64,
}

/// What became of a record.
#[derive(Debug)]
#[must_use = "a record whose keys are to be read is not counted yet"]
pub(crate) enum Recorded<'d> {
    /// Its frame is counted, or its problem.
    Counted,
    /// Nothing yet: its data frame needs its transmitter's keys read first, and
    /// [`AirtimeCore::answer`] counts it with the read.
    Read(Pending<'d>),
}

/// A record whose data frame waits for the read of its transmitter's keys the ring asked for.
#[derive(Debug)]
#[must_use = "the record is counted only by the read's answer"]
pub(crate) struct Pending<'d> {
    transmission: Transmission<'d>,
    frame: Frame<'d>,
    request: KeysRequest<'d>,
}

impl<'d> Pending<'d> {
    /// The read it waits for: whose keys, and why.
    #[must_use]
    pub(crate) const fn request(&self) -> &KeysRequest<'d> {
        &self.request
    }
}

/// What a tick hands out.
#[derive(Debug)]
#[must_use = "the seconds are to be written and the problems logged"]
pub(crate) struct Tick {
    /// The seconds ready to be written, in order.
    pub(crate) seconds: Vec<(RunSecond, Second)>,
    /// The problems to log: none but every [`PROBLEMS_LOGGED_EVERY`] ticks.
    pub(crate) problems: Tally<Problem>,
}

/// What the stop hands out.
#[derive(Debug)]
#[must_use = "the seconds are to be written and the problems logged"]
pub(crate) struct Stopped {
    /// The rest of the run's seconds, in order.
    pub(crate) seconds: Vec<(RunSecond, Second)>,
    /// The problems left.
    pub(crate) problems: Tally<Problem>,
    /// The status at the stop.
    pub(crate) status: Status,
}

/// What the airtime has seen: plain data, which the loop logs at the stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Status {
    /// The records received, whatever became of them.
    pub(crate) records: u64,
    /// How often each reason decided whether to read a radio's keys again.
    pub(crate) rereads: Rereads,
}

impl AirtimeCore {
    /// Nothing counted yet, of a run whose t = 0 is `zero` on `CLOCK_MONOTONIC`, wmediumd's clock,
    /// with each radio's `basic` rates.
    #[must_use]
    pub(crate) fn new(basic: BasicRatesOf, zero: Duration) -> Self {
        Self {
            basic,
            ring: KeyRing::default(),
            seconds: Seconds::new(zero),
            problems: Tally::new(),
            ticks: 0,
            records: 0,
        }
    }

    /// Counts the frame of `datagram`, received at `now` (run time), or its problem; or, for a
    /// data frame whose transmitter's keys are read first, nothing yet.
    pub(crate) fn record<'d>(&mut self, datagram: &'d [u8], now: Duration) -> Recorded<'d> {
        self.records = self.records.saturating_add(1);
        let transmission = match Transmission::parse(datagram) {
            Ok(transmission) => transmission,
            Err(e) => {
                self.problems.add(Problem::Record(e));
                return Recorded::Counted;
            }
        };
        let frame = match frame::classify(transmission.prefix()) {
            Ok(frame) => frame,
            Err(e) => {
                // The frame, and the records lost before it, as for a late frame.
                self.seconds.miss(&transmission);
                self.problems.add(Problem::Frame(e));
                return Recorded::Counted;
            }
        };
        let category = match frame.kind {
            Kind::Management(category) => category.into(),
            Kind::Control | Kind::Extension | Kind::NoData => Category::Other,
            Kind::Data(data) => match self.ring.open(transmission.sender(), &data, now) {
                Opening::Decided(decided) => self.decided(Ok(decided), frame.addressing),
                Opening::Read(request) => {
                    return Recorded::Read(Pending {
                        transmission,
                        frame,
                        request,
                    });
                }
            },
            Kind::Unreadable(e) => {
                self.problems.add(Problem::Data(e));
                Category::Undecrypted
            }
        };
        self.count(&transmission, frame, category);
        Recorded::Counted
    }

    /// Counts the record of `pending`, its data frame decided at `now` with `read`, the read its
    /// ring asked for: undecrypted, with the read's error, if the read failed.
    pub(crate) fn answer(
        &mut self,
        pending: Pending<'_>,
        read: Result<Vec<InstalledKey>, KeysError>,
        now: Duration,
    ) {
        let Pending {
            transmission,
            frame,
            request,
        } = pending;
        let decided = self.ring.answer(request, read, now);
        let category = self.decided(decided, frame.addressing);
        self.count(&transmission, frame, category);
    }

    /// The seconds that ended [`account::LAG`] or more before `now` (run time), and the problems
    /// if they are due: every [`PROBLEMS_LOGGED_EVERY`] ticks.
    pub(crate) fn tick(&mut self, now: Duration) -> Tick {
        self.ticks = self.ticks.saturating_add(1);
        let problems = if self.ticks >= PROBLEMS_LOGGED_EVERY {
            self.ticks = 0;
            self.problems.take()
        } else {
            Tally::new()
        };
        Tick {
            seconds: self.seconds.ready(now),
            problems,
        }
    }

    /// The rest of the run's seconds, the run having stopped at `now` (run time) and the records
    /// queued then counted ([`Seconds::rest`]); the problems left, and the status.
    pub(crate) fn stop(mut self, now: Duration) -> Stopped {
        let status = self.status();
        Stopped {
            seconds: self.seconds.rest(now),
            problems: self.problems,
            status,
        }
    }

    /// The problems it holds, of a loop that failed: without the stop's seconds and status.
    pub(crate) fn into_problems(self) -> Tally<Problem> {
        self.problems
    }

    /// What the airtime has seen so far.
    #[must_use]
    pub(crate) fn status(&self) -> Status {
        Status {
            records: self.records,
            rereads: self.ring.rereads().clone(),
        }
    }

    /// The category of a data frame addressed as `addressing` says, `decided`, or whose keys
    /// could not be read: undecrypted, with its problem, if it stays closed.
    fn decided(&mut self, decided: Result<Decided, KeysError>, addressing: Addressing) -> Category {
        let undecrypted = match decided {
            Ok(Decided::Opened(opened)) => return payload::category(opened, addressing),
            Ok(Decided::Closed(e)) => Undecrypted::Unopened(e),
            Err(e) => Undecrypted::Unread(e),
        };
        self.problems.add(Problem::Undecrypted(undecrypted));
        Category::Undecrypted
    }

    /// Counts `transmission`'s frame, of `category`.
    fn count(&mut self, transmission: &Transmission<'_>, frame: Frame<'_>, category: Category) {
        let sender = transmission.sender();
        // The basic rates of the sender's node on the frame's band, its radio's for a radio's
        // frame (ADR-112 item 3); a node unknown here, or an address of no node: the mandatory
        // rates alone.
        let basic = sender
            .node()
            .and_then(|node| self.basic.get(&Radio::new(node, transmission.band())));
        let mandatory = BasicRates::default();
        let airtime = account::airtime(transmission, frame, basic.unwrap_or(&mandatory));
        if let Some(mismatch) = airtime.mismatch {
            self.problems.add(Problem::Txtime(mismatch));
        }
        self.seconds
            .add(transmission, sender.node(), category, airtime);
    }
}

/// A protected data frame that stays closed.
#[derive(Debug, Error)]
pub(crate) enum Undecrypted {
    /// No key of its transmitter opens it.
    #[error(transparent)]
    Unopened(Unopened),
    /// Its transmitter's keys cannot be read.
    #[error("reading the keys")]
    Unread(#[source] KeysError),
}

impl Undecrypted {
    /// A stable label for logs.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Unopened(e) => e.kind(),
            Self::Unread(e) => e.kind(),
        }
    }
}

/// Something about a record that is not as it should be.
#[derive(Debug, Error)]
pub(crate) enum Problem {
    /// A datagram that is no frame record.
    #[error("a frame record")]
    Record(#[source] RecordError),
    /// A frame without its header.
    #[error("a frame")]
    Frame(#[source] ShortFrame),
    /// A TXTIME that is not wmediumd's.
    #[error("a TXTIME")]
    Txtime(#[source] Mismatch),
    /// A data frame without its headers.
    #[error("a data frame")]
    Data(#[source] NoDataHeader),
    /// A protected data frame that stays closed.
    #[error("a protected data frame")]
    Undecrypted(#[source] Undecrypted),
}

impl Counted for Problem {
    const LOGGED_AS: &'static str = "airtime records with problems";

    fn kind(&self) -> &'static str {
        match self {
            Self::Record(e) => e.kind(),
            Self::Frame(_) => "frame-short",
            Self::Txtime(_) => "txtime-mismatch",
            Self::Data(e) => e.kind(),
            Self::Undecrypted(e) => e.kind(),
        }
    }
}

#[cfg(test)]
mod tests;
