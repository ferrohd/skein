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
//! [`Share`]: super::frame::Share

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::{Serialize, Serializer};
use skein_common::identity::NodeId;
use skein_common::regulatory::Band;

use super::account::{Channel, Second, Totals};
use super::frame::Category;
use crate::testbed::csv::{self, CsvError, FileSpec, Record, RunTime, Sink, Writer, WriterGone};

/// The files, in the order of their indices.
const AIRTIME: usize = 0;
const CHANNEL: usize = 1;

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

impl Serialize for Percent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{}.{:04}", self.0 / 10_000, self.0 % 10_000))
    }
}

#[derive(Debug, Serialize)]
struct AirtimeRecord {
    t_s: RunTime,
    band: &'static str,
    node: Option<u8>,
    category: &'static str,
    frames: u64,
    tries: u64,
    bytes: u64,
    airtime_us: u64,
}

#[derive(Debug, Serialize)]
struct ChannelRecord {
    t_s: RunTime,
    band: &'static str,
    frames: u64,
    busy_us: u64,
    busy_pct: Percent,
    control_us: u64,
    control_pct: Percent,
    flood_us: u64,
    flood_pct: Percent,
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
            } => csv.serialize(AirtimeRecord {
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
                csv.serialize(ChannelRecord {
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
        spec("airtime.csv", &AIRTIME_COLUMNS),
        spec("channel.csv", &CHANNEL_COLUMNS),
    ];
    let (sink, writer) = csv::start("airtime rows", &files)?;
    Ok((Rows(sink), writer))
}

#[cfg(test)]
mod tests;
