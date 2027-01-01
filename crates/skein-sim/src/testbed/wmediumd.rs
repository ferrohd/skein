// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's configuration for a run (ADR-090, ADR-096): the stations, one medium per band, and
//! every link skein-sim never sets cut, each for its reason.
//!
//! wmediumd knows a station by its interface MAC (08 §2.3), so the stations are the radios' 04 §9
//! MACs, which the interfaces the node makes on them get (ADR-093). A frame waits for the queued
//! frames of every station of its medium (`queue_frame`), and stations the configuration does not
//! group all share medium 0; grouping each band's stations keeps one band's airtime from delaying
//! the other (#211). Every node of a scenario has its `mesh24` on 1+5 and its `mesh5` on the
//! scenario's pair (08 §2.2), so one medium per band is one medium per channel; nodes given other
//! mesh names, whose `mesh5` pairs may differ, still share the one `mesh5` medium (ADR-096).
//!
//! The links (ADR-125, ADR-130): wmediumd starts in SNR mode with its default SNR on every link
//! (`SNR_DEFAULT`, 30 dB), and skein-sim sets those of the radios whose bands run on one channel
//! over the wserver socket (S2.08). Its delivery ignores the media and the channels
//! (`deliver_frame`): a group-addressed frame goes to every station whose link from the sender
//! gives at least −90 dBm (`CCA_THRESHOLD`), and hwsim refuses each copy to a radio without an
//! interface on the frame's channel, which wmediumd logs. So the file cuts every other pair at
//! [`CUT_SNR`], under that threshold, for a [`Cut`] reason:
//! - across bands, a node's own two radios too (ADR-125);
//! - with a radio whose band is down, as a `uas` node's `mesh5`: the node makes no interface on it;
//! - between radios whose bands run on different channels, as nodes with different mesh names.
//!
//! Whether a band runs, and its channel, are the run's link plan's ([`LinkPlan::channels`]), fixed
//! for the run. skein-sim sets exactly the other pairs ([`LinkUpdates`]), so each cut holds for the
//! run, power events included. A radar that moves a node's `mesh5` is not in the plan: until its
//! peers follow it, hwsim refuses the copies between them.
//!
//! [`LinkPlan::channels`]: skein_sim_model::link::LinkPlan::channels
//! [`LinkUpdates`]: super::air::LinkUpdates

use std::collections::BTreeMap;
use std::fmt;

use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Band, Khz};
use skein_sim_model::link::CUT_SNR;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use super::plan::{NodeBed, Plan, Radio};

/// What wmediumd reads: the run's radios, in its station order, and the links it cuts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WmediumdConfig {
    /// Node by node in ID order, each node's radios in band order: station `i` is `stations[i]`.
    stations: Vec<Station>,
}

/// A station's place in wmediumd's order: its index in the file's `ids`, by which the media and
/// the links name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct StationIndex(usize);

impl fmt::Display for StationIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A station: a node's radio, and whether its band runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Station {
    radio: Radio,
    tuning: Tuning,
}

/// Whether a radio's band runs, as the run's link plan has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tuning {
    /// It runs on the channel of this frequency.
    On(Khz),
    /// It is down: the node makes no interface on the radio.
    Down,
}

/// Why the configuration cuts a pair of stations for the run. The text form is the comment the
/// file gives the pair's link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(crate) enum Cut {
    /// The two radios are on different bands, a node's own two too (ADR-125).
    #[strum(to_string = "across-bands")]
    AcrossBands,
    /// The band of either radio is down.
    #[strum(to_string = "band-down")]
    BandDown,
    /// Both bands run, on different channels.
    #[strum(to_string = "other-channel")]
    OtherChannel,
}

impl TextForm for Cut {
    const WHAT: &'static str = "cut";
}

/// What wmediumd holds for a pair of stations through the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pair {
    /// The file cuts it, and skein-sim never sets it.
    Cut(Cut),
    /// Both bands run on one channel: skein-sim sets each direction from the link plan (ADR-105).
    Planned,
}

impl Station {
    /// What wmediumd holds between this station and `other`.
    fn pair(self, other: Self) -> Pair {
        if self.radio.band() != other.radio.band() {
            return Pair::Cut(Cut::AcrossBands);
        }
        match (self.tuning, other.tuning) {
            (Tuning::Down, _) | (_, Tuning::Down) => Pair::Cut(Cut::BandDown),
            (Tuning::On(frequency), Tuning::On(other_frequency))
                if frequency == other_frequency =>
            {
                Pair::Planned
            }
            (Tuning::On(_), Tuning::On(_)) => Pair::Cut(Cut::OtherChannel),
        }
    }
}

impl WmediumdConfig {
    /// The configuration of `plan`'s radios, each band running as its link plan has it.
    #[must_use]
    pub(crate) fn of(plan: &Plan) -> Self {
        let channels: BTreeMap<Radio, Khz> = plan
            .links()
            .channels()
            .map(|(node, band, frequency)| (Radio::new(node, band), frequency))
            .collect();
        let stations = plan
            .nodes()
            .iter()
            .flat_map(NodeBed::radios)
            .map(|radio| Station {
                radio,
                tuning: channels
                    .get(&radio)
                    .map_or(Tuning::Down, |&frequency| Tuning::On(frequency)),
            })
            .collect();
        Self { stations }
    }

    /// The stations' addresses, in wmediumd's order.
    pub(crate) fn stations(&self) -> impl Iterator<Item = MacAddress> + '_ {
        self.stations.iter().map(|station| station.radio.address())
    }

    /// The media, one per band in [`Band::VARIANTS`]' order, each with its stations. Every station
    /// is in exactly one, by construction.
    pub(crate) fn media(
        &self,
    ) -> impl Iterator<Item = (Band, impl Iterator<Item = StationIndex> + '_)> + '_ {
        Band::VARIANTS.iter().map(|&band| {
            let stations = self
                .indexed()
                .filter(move |(_, station)| station.radio.band() == band)
                .map(|(index, _)| index);
            (band, stations)
        })
    }

    /// The links the file cuts, each with its reason: every pair of stations skein-sim never sets,
    /// once, lower index first. wmediumd mirrors a link listed in one direction only
    /// (`load_config`).
    pub(crate) fn cut_links(&self) -> impl Iterator<Item = (StationIndex, StationIndex, Cut)> + '_ {
        self.indexed().flat_map(move |(from, station)| {
            self.indexed()
                .skip(from.0.saturating_add(1))
                .filter_map(move |(to, other)| match station.pair(other) {
                    Pair::Cut(cut) => Some((from, to, cut)),
                    Pair::Planned => None,
                })
        })
    }

    /// Each station, with its index.
    fn indexed(&self) -> impl Iterator<Item = (StationIndex, Station)> + '_ {
        self.stations
            .iter()
            .enumerate()
            .map(|(index, &station)| (StationIndex(index), station))
    }
}

/// The configuration file, in wmediumd's libconfig syntax.
impl fmt::Display for WmediumdConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "# A skein-sim run's wmediumd (ADR-096): its radios' 04 §9 MACs, one medium per band.\n\
             # Cut for the run, each with its reason: every link skein-sim never sets (ADR-125,\n\
             # ADR-130). The others start at wmediumd's default SNR until skein-sim sets them.\n\
             ifaces :\n{\n  ids = [\n",
        )?;
        for (i, mac) in self.stations().enumerate() {
            let separator = if i == 0 { "" } else { ",\n" };
            write!(f, "{separator}    \"{mac}\"")?;
        }
        f.write_str("\n  ];\n  medium_array = (\n")?;
        for (m, (_, medium)) in self.media().enumerate() {
            f.write_str(if m == 0 { "    (" } else { ",\n    (" })?;
            for (i, index) in medium.enumerate() {
                let separator = if i == 0 { " " } else { ", " };
                write!(f, "{separator}{index}")?;
            }
            f.write_str(" )")?;
        }
        f.write_str("\n  );\n  links = (\n")?;
        let snr = CUT_SNR.db();
        let mut links = self.cut_links().peekable();
        while let Some((from, to, cut)) = links.next() {
            let comma = if links.peek().is_some() { "," } else { "" };
            writeln!(f, "    ({from}, {to}, {snr}){comma} # {cut}")?;
        }
        f.write_str("  );\n};\n")
    }
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
