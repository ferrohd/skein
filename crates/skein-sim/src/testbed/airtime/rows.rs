// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The airtime's files (ADR-112, ADR-113), in the run's `metrics/`, a row set per second of the run: `t_s`
//! is the second's start, as the other files write times.
//!
//! - `airtime.csv`: `t_s,band,node,category,frames,tries,bytes,airtime_us`, for each band,
//!   transmitting node (empty for an address no node has) and category with a frame in the
//!   second. `bytes` are the frames' lengths without FCS; `airtime_us` the time they kept the
//!   medium.
//! - `channel.csv`: `t_s,band,frames,busy_us,busy_pct,control_us,control_pct,flood_us,flood_pct,
//!   missed`, for every band each second: `busy_us` the airtime of every frame, `control_us` of
//!   the control traffic (REQ-NET-06) and `flood_us` of batman-adv's floods ([`Share`]), each
//!   share of the second exact to its µs; `missed` the frames not accounted.
//!
//! [`read_channel`] and [`read_airtime`] read `channel.csv` and `airtime.csv` back, for the run's
//! asserts (ADR-127, ADR-134).
//!
//! [`Share`]: super::frame::Share

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use skein_common::identity::NodeId;
use skein_common::regulatory::Band;
use skein_sim_model::records::{AirtimeSample, ChannelSecond};

use super::account::{Channel, Second, Totals};
use super::frame::Category;
use crate::testbed::csv::{
    self, CsvError, FileSpec, ReadError, Record, RowProblem, RunTime, Sink, Writer, WriterGone,
    node,
};

/// The files, in the order of their indices.
const AIRTIME: usize = 0;
const CHANNEL: usize = 1;
/// Their names, in the run's `metrics/`.
const AIRTIME_FILE: &str = "airtime.csv";
const CHANNEL_FILE: &str = "channel.csv";

const AIRTIME_COLUMNS: [&str; 8] = [
    "t_s",
    "band",
    "node",
    "category",
    "frames",
    "tries",
    "bytes",
    "airtime_us",
];
const CHANNEL_COLUMNS: [&str; 10] = [
    "t_s",
    "band",
    "frames",
    "busy_us",
    "busy_pct",
    "control_us",
    "control_pct",
    "flood_us",
    "flood_pct",
    "missed",
];

/// A row of one of the airtime's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AirtimeRow {
    /// A band, node and category in a second.
    Airtime {
        /// The second.
        second: u64,
        /// The band.
        band: Band,
        /// The transmitting node.
        node: Option<NodeId>,
        /// The category.
        category: Category,
        /// Its frames.
        totals: Totals,
    },
    /// A band in a second.
    Channel {
        /// The second.
        second: u64,
        /// The band.
        band: Band,
        /// Its frames.
        channel: Channel,
    },
}

impl AirtimeRow {
    /// The rows of `second`: its airtime, then its channels.
    pub(super) fn of(at: u64, second: &Second) -> impl Iterator<Item = Self> + '_ {
        let airtime = second
            .airtime
            .iter()
            .map(move |(&(band, node, category), &totals)| Self::Airtime {
                second: at,
                band,
                node,
                category,
                totals,
            });
        let channels = second
            .channels
            .iter()
            .map(move |(&band, &channel)| Self::Channel {
                second: at,
                band,
                channel,
            });
        airtime.chain(channels)
    }

    const fn file(&self) -> usize {
        match self {
            Self::Airtime { .. } => AIRTIME,
            Self::Channel { .. } => CHANNEL,
        }
    }
}

/// A duration in whole µs.
fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// A share of a second in %, from µs: exact to four decimals.
#[derive(Debug, Clone, Copy)]
struct Percent(u64);

/// The digits of a [`Percent`]'s fraction.
const PERCENT_DIGITS: usize = 4;

impl Serialize for Percent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{}.{:04}", self.0 / 10_000, self.0 % 10_000))
    }
}

/// A [`Percent`] as it is read back: the number its text is.
#[derive(Debug, Clone, Copy)]
struct ReadPercent(f64);

impl<'de> Deserialize<'de> for ReadPercent {
    /// A share as [`Percent`] writes it, and only so: digits, a point, four digits.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let written = text.split_once('.').is_some_and(|(whole, fraction)| {
            digits(whole) && digits(fraction) && fraction.len() == PERCENT_DIGITS
        });
        match text.parse() {
            Ok(share) if written => Ok(Self(share)),
            Ok(_) | Err(_) => Err(serde::de::Error::custom(format_args!(
                "a share is a percentage with four decimals: {text:?}"
            ))),
        }
    }
}

/// A row of `airtime.csv` as it is written (`S`: `&'static str`) and read (`String`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AirtimeRecord<S> {
    t_s: RunTime,
    band: S,
    node: Option<u8>,
    category: S,
    frames: u64,
    tries: u64,
    bytes: u64,
    airtime_us: u64,
}

/// A row of `channel.csv` as it is written (`S`: `&'static str`, `P`: [`Percent`]) and read
/// (`String`, [`ReadPercent`]).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelRecord<S, P> {
    t_s: RunTime,
    band: S,
    frames: u64,
    busy_us: u64,
    busy_pct: P,
    control_us: u64,
    control_pct: P,
    flood_us: u64,
    flood_pct: P,
    missed: u64,
}

impl Record for AirtimeRow {
    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        match *self {
            Self::Airtime {
                second,
                band,
                node,
                category,
                totals,
            } => csv.serialize(AirtimeRecord::<&str> {
                t_s: RunTime(Duration::from_secs(second)),
                band: band.into(),
                node: node.map(NodeId::get),
                category: category.into(),
                frames: totals.frames,
                tries: totals.tries,
                bytes: totals.bytes,
                airtime_us: micros(totals.time),
            }),
            Self::Channel {
                second,
                band,
                channel,
            } => {
                let [busy, control, flood] =
                    [channel.busy, channel.control, channel.flood].map(micros);
                csv.serialize(ChannelRecord::<&str, Percent> {
                    t_s: RunTime(Duration::from_secs(second)),
                    band: band.into(),
                    frames: channel.frames,
                    busy_us: busy,
                    busy_pct: Percent(busy),
                    control_us: control,
                    control_pct: Percent(control),
                    flood_us: flood,
                    flood_pct: Percent(flood),
                    missed: channel.missed,
                })
            }
        }
    }
}

/// The recorder's end of the channel to the airtime's writer.
#[derive(Debug, Clone)]
pub(super) struct Rows(Sink<AirtimeRow>);

impl Rows {
    /// A channel whose other end the caller reads: for the tests.
    #[cfg(test)]
    pub(super) fn channel() -> (Self, tokio::sync::mpsc::Receiver<csv::Message<AirtimeRow>>) {
        let (sink, receiver) = Sink::channel();
        (Self(sink), receiver)
    }

    /// Hands the rows of the seconds `seconds` to the writer, and has them written out.
    pub(super) async fn write(&self, seconds: &[(u64, Second)]) -> Result<(), WriterGone> {
        if seconds.is_empty() {
            return Ok(());
        }
        for (at, second) in seconds {
            for row in AirtimeRow::of(*at, second) {
                self.0.send(row.file(), row).await?;
            }
        }
        self.0.flush().await
    }
}

/// Makes the airtime's files in `dir` with their headers, and starts their writer.
pub(super) fn start(dir: &Path) -> Result<(Rows, Writer), CsvError> {
    let spec = |name: &str, columns: &'static [&'static str]| {
        Some(FileSpec {
            path: dir.join(name),
            columns,
        })
    };
    let files = [
        spec(AIRTIME_FILE, &AIRTIME_COLUMNS),
        spec(CHANNEL_FILE, &CHANNEL_COLUMNS),
    ];
    let (sink, writer) = csv::start("airtime rows", &files)?;
    Ok((Rows(sink), writer))
}

/// Reads `channel.csv` in `dir`, the run's `metrics/`: each band's seconds.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the airtime's writer writes.
pub(crate) fn read_channel(dir: &Path) -> Result<Vec<ChannelSecond>, ReadError> {
    csv::read(
        &dir.join(CHANNEL_FILE),
        &CHANNEL_COLUMNS,
        |record: ChannelRecord<String, ReadPercent>| {
            Ok(Some(ChannelSecond {
                t: record.t_s.0,
                band: record.band.parse().map_err(RowProblem::Name)?,
                busy_pct: record.busy_pct.0,
                control_pct: record.control_pct.0,
                flood_pct: record.flood_pct.0,
            }))
        },
    )
}

/// Reads `airtime.csv` in `dir`, the run's `metrics/`: each band's frames and their airtime in each
/// second, by transmitter and category.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the airtime's writer writes.
pub(crate) fn read_airtime(dir: &Path) -> Result<Vec<AirtimeSample>, ReadError> {
    csv::read(
        &dir.join(AIRTIME_FILE),
        &AIRTIME_COLUMNS,
        |record: AirtimeRecord<String>| {
            Ok(Some(AirtimeSample {
                t: record.t_s.0,
                band: record.band.parse()?,
                node: record.node.map(node).transpose()?,
                category: record.category.parse()?,
                frames: record.frames,
                airtime: Duration::from_micros(record.airtime_us),
            }))
        },
    )
}

#[cfg(test)]
mod tests;
