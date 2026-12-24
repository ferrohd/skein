// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's configuration for a run (ADR-090, ADR-096): the stations, one medium per band, and
//! the links across bands cut.
//!
//! wmediumd knows a station by its interface MAC (08 §2.3), so the stations are the radios' 04 §9
//! MACs, which the interfaces the node makes on them get (ADR-093). A frame waits for the queued
//! frames of every station of its medium (`queue_frame`), and stations the configuration does not
//! group all share medium 0; grouping each band's stations keeps one band's airtime from delaying
//! the other (#211). Every node of a scenario has its `mesh24` on 1+5 and its `mesh5` on the
//! scenario's pair (08 §2.2), so one medium per band is one medium per channel.
//!
//! The links (ADR-125): wmediumd starts in SNR mode with its default SNR on every link
//! (`SNR_DEFAULT`, 30 dB), and skein-sim sets those within a band over the wserver socket (S2.08).
//! Its delivery ignores the media (`deliver_frame`): a group-addressed frame goes to every station
//! whose link from the sender gives at least −90 dBm (`CCA_THRESHOLD`), and hwsim refuses each copy
//! to a radio on another channel, which wmediumd logs. So the file cuts every pair across bands, a
//! node's own two radios too, at [`CUT_SNR`], under that threshold: no copy crosses bands.
//! skein-sim never sets these pairs, so the cut holds for the run.

use std::fmt;

use skein_common::identity::MacAddress;
use skein_common::regulatory::Band;
use skein_sim_model::link::CUT_SNR;
use strum::VariantArray as _;

use super::plan::{NodeBed, Plan, Radio};

/// What wmediumd reads: the run's radios, in its station order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WmediumdConfig {
    /// Node by node in ID order, each node's radios in band order: station `i` is `stations[i]`.
    stations: Vec<Radio>,
}

impl WmediumdConfig {
    /// The configuration of `plan`'s radios.
    #[must_use]
    pub(crate) fn of(plan: &Plan) -> Self {
        Self {
            stations: plan.nodes().iter().flat_map(NodeBed::radios).collect(),
        }
    }

    /// The stations' addresses, in wmediumd's order.
    pub(crate) fn stations(&self) -> impl Iterator<Item = MacAddress> + '_ {
        self.stations.iter().map(|radio| radio.address())
    }

    /// The media, one per band in [`Band::VARIANTS`]' order: the indexes of their stations. Every
    /// station is in exactly one, by construction.
    #[must_use]
    pub(crate) fn media(&self) -> Vec<Vec<usize>> {
        Band::VARIANTS
            .iter()
            .map(|&band| {
                self.stations
                    .iter()
                    .enumerate()
                    .filter(|(_, radio)| radio.band() == band)
                    .map(|(index, _)| index)
                    .collect()
            })
            .collect()
    }

    /// The links the file cuts: the pairs of stations across bands, each once, lower index first.
    /// wmediumd mirrors a link listed in one direction only (`load_config`).
    pub(crate) fn cut_links(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.stations
            .iter()
            .enumerate()
            .flat_map(move |(from, radio)| {
                self.stations
                    .iter()
                    .enumerate()
                    .skip(from.saturating_add(1))
                    .filter(move |(_, other)| other.band() != radio.band())
                    .map(move |(to, _)| (from, to))
            })
    }
}

/// The configuration file, in wmediumd's libconfig syntax.
impl fmt::Display for WmediumdConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "# A skein-sim run's wmediumd (ADR-096): its radios' 04 §9 MACs, one medium per band.\n\
             # Links across bands cut (ADR-125); the others start at wmediumd's default SNR until\n\
             # skein-sim sets them.\n\
             ifaces :\n{\n  ids = [\n",
        )?;
        for (i, mac) in self.stations().enumerate() {
            let separator = if i == 0 { "" } else { ",\n" };
            write!(f, "{separator}    \"{mac}\"")?;
        }
        f.write_str("\n  ];\n  medium_array = (\n")?;
        for (m, medium) in self.media().iter().enumerate() {
            f.write_str(if m == 0 { "    (" } else { ",\n    (" })?;
            for (i, index) in medium.iter().enumerate() {
                let separator = if i == 0 { " " } else { ", " };
                write!(f, "{separator}{index}")?;
            }
            f.write_str(" )")?;
        }
        f.write_str("\n  );\n  links = (\n")?;
        let snr = CUT_SNR.db();
        for (i, (from, to)) in self.cut_links().enumerate() {
            let separator = if i == 0 { "" } else { ",\n" };
            write!(f, "{separator}    ({from}, {to}, {snr})")?;
        }
        f.write_str("\n  );\n};\n")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use skein_common::identity::NodeId;
    use skein_sim_model::scenario::EudLink;

    use super::*;

    fn id(n: u8) -> NodeId {
        NodeId::new(n).expect("test node ID")
    }

    /// The links of `file` as wmediumd reads them: `(from, to, SNR)`.
    fn links_in(file: &str) -> Vec<(usize, usize, i32)> {
        let (_, links) = file.split_once("  links = (\n").expect("a links list");
        let (links, _) = links.split_once("\n  );").expect("the list's end");
        links
            .lines()
            .map(|line| {
                let link = line
                    .trim()
                    .trim_end_matches(',')
                    .strip_prefix('(')
                    .and_then(|link| link.strip_suffix(')'))
                    .expect("a link in parentheses");
                let mut parts = link.split(", ");
                let mut next = || parts.next().expect("three numbers");
                let (from, to, snr) = (next(), next(), next());
                (
                    from.parse().expect("an index"),
                    to.parse().expect("an index"),
                    snr.parse().expect("an SNR"),
                )
            })
            .collect()
    }

    #[test]
    fn the_file_lists_each_nodes_two_radios_groups_them_by_band_and_cuts_across_bands() {
        let plan = Plan::of_nodes([
            (id(7), None),
            (id(1), Some(EudLink::Attached)),
            (id(4), None),
        ]);
        let expected = "\
# A skein-sim run's wmediumd (ADR-096): its radios' 04 §9 MACs, one medium per band.
# Links across bands cut (ADR-125); the others start at wmediumd's default SNR until
# skein-sim sets them.
ifaces :
{
  ids = [
    \"02:73:00:01:00:24\",
    \"02:73:00:01:00:05\",
    \"02:73:00:04:00:24\",
    \"02:73:00:04:00:05\",
    \"02:73:00:07:00:24\",
    \"02:73:00:07:00:05\"
  ];
  medium_array = (
    ( 0, 2, 4 ),
    ( 1, 3, 5 )
  );
  links = (
    (0, 1, -10),
    (0, 3, -10),
    (0, 5, -10),
    (1, 2, -10),
    (1, 4, -10),
    (2, 3, -10),
    (2, 5, -10),
    (3, 4, -10),
    (4, 5, -10)
  );
};
";
        assert_eq!(WmediumdConfig::of(&plan).to_string(), expected);
    }

    #[test]
    fn a_single_node_has_a_medium_of_one_station_per_band_and_its_two_radios_cut() {
        let config = WmediumdConfig::of(&Plan::of_nodes([(id(9), None)]));
        assert_eq!(config.media(), [vec![0], vec![1]]);
        let file = config.to_string();
        assert!(file.contains("    ( 0 ),\n    ( 1 )\n"), "{file}");
        assert_eq!(links_in(&file), [(0, 1, -10)]);
    }

    proptest! {
        #[test]
        fn every_station_is_in_the_one_medium_of_its_band(
            ids in prop::collection::btree_set(1..=254_u8, 1..=50),
        ) {
            let plan = Plan::of_nodes(ids.iter().map(|&n| (id(n), None)));
            let config = WmediumdConfig::of(&plan);
            let addresses: Vec<MacAddress> = config.stations().collect();
            prop_assert_eq!(addresses.len(), ids.len().saturating_mul(2));
            let mut seen = vec![0_u8; addresses.len()];
            for (&band, medium) in Band::VARIANTS.iter().zip(config.media()) {
                for index in medium {
                    // The fork does not check the indexes (#211): each must name a station.
                    let address = addresses.get(index).copied();
                    prop_assert!(address.is_some(), "index {} of {}", index, addresses.len());
                    let (_, role) = address.and_then(MacAddress::decode).expect("a Skein MAC");
                    prop_assert_eq!(role.band(), Some(band));
                    seen[index] = seen[index].saturating_add(1);
                }
            }
            prop_assert!(seen.iter().all(|&n| n == 1), "{:?}", seen);
        }

        #[test]
        fn the_file_cuts_every_pair_across_bands_once_and_no_pair_within_one(
            ids in prop::collection::btree_set(1..=254_u8, 1..=50),
        ) {
            let config = WmediumdConfig::of(&Plan::of_nodes(ids.iter().map(|&n| (id(n), None))));
            let bands: Vec<Band> = config
                .stations()
                .map(|address| {
                    MacAddress::decode(address).and_then(|(_, role)| role.band()).expect("a radio's MAC")
                })
                .collect();
            let mut cut = BTreeSet::new();
            for (from, to, snr) in links_in(&config.to_string()) {
                // Plus wmediumd's −91 dBm noise, under −90 dBm (`CCA_THRESHOLD`): `deliver_frame`
                // sends no copy.
                prop_assert!(snr < 1, "({}, {}, {})", from, to, snr);
                prop_assert!(from < to && to < bands.len(), "({}, {}) of {}", from, to, bands.len());
                prop_assert_ne!(bands[from], bands[to], "({}, {}) within a band", from, to);
                prop_assert!(cut.insert((from, to)), "({}, {}) twice", from, to);
            }
            // Each node's mesh24 with every node's mesh5, its own too.
            prop_assert_eq!(cut.len(), ids.len().saturating_mul(ids.len()));
        }
    }
}
