// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's configuration for a run (ADR-090, ADR-096): the stations, and one medium per band.
//!
//! wmediumd knows a station by its interface MAC (08 §2.3), so the stations are the radios' 04 §9
//! MACs, which the interfaces the node makes on them get (ADR-093). A frame waits for the queued
//! frames of every station of its medium (`queue_frame`), and stations the configuration does not
//! group all share medium 0; grouping each band's stations keeps one band's airtime from delaying
//! the other (#211). Every node of a scenario has its `mesh24` on 1+5 and its `mesh5` on the
//! scenario's pair (08 §2.2), so one medium per band is one medium per channel.
//!
//! The configuration sets no links: wmediumd then starts in SNR mode with its default SNR on every
//! link (`SNR_DEFAULT`), until skein-sim sets them over the wserver socket (S2.08).

use std::fmt::{self, Write as _};

use skein_common::identity::MacAddress;
use skein_common::regulatory::Band;
use strum::VariantArray as _;

use super::plan::{NodeBed, Plan, Radio};

/// What wmediumd reads: the run's radios, in its station order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmediumdConfig {
    /// Node by node in ID order, each node's radios in band order: station `i` is `stations[i]`.
    stations: Vec<Radio>,
}

impl WmediumdConfig {
    /// The configuration of `plan`'s radios.
    #[must_use]
    pub fn of(plan: &Plan) -> Self {
        Self {
            stations: plan.nodes().iter().flat_map(NodeBed::radios).collect(),
        }
    }

    /// The stations' addresses, in wmediumd's order.
    pub fn stations(&self) -> impl Iterator<Item = MacAddress> + '_ {
        self.stations.iter().map(|radio| radio.address())
    }

    /// The media, one per band in [`Band::VARIANTS`]' order: the indexes of their stations. Every
    /// station is in exactly one, by construction.
    #[must_use]
    pub fn media(&self) -> Vec<Vec<usize>> {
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
}

/// The configuration file, in wmediumd's libconfig syntax.
impl fmt::Display for WmediumdConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "# A skein-sim run's wmediumd (ADR-096): its radios' 04 §9 MACs, one medium per band.\n\
             # No links: each starts at wmediumd's default SNR until skein-sim sets it.\n\
             ifaces :\n{\n  ids = [\n",
        )?;
        let ids: Vec<String> = self
            .stations()
            .map(|mac| format!("    \"{mac}\""))
            .collect();
        writeln!(f, "{}", ids.join(",\n"))?;
        f.write_str("  ];\n  medium_array = (\n")?;
        let media: Vec<String> = self
            .media()
            .iter()
            .map(|medium| {
                let mut line = String::from("    (");
                for (i, index) in medium.iter().enumerate() {
                    let separator = if i == 0 { " " } else { ", " };
                    // Writing to a String cannot fail.
                    let _ = write!(line, "{separator}{index}");
                }
                line.push_str(" )");
                line
            })
            .collect();
        writeln!(f, "{}", media.join(",\n"))?;
        f.write_str("  );\n};\n")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use skein_common::config::NodeId;

    use super::*;
    use crate::scenario::EudLink;

    fn id(n: u8) -> NodeId {
        NodeId::new(n).expect("test node ID")
    }

    #[test]
    fn the_file_lists_each_nodes_two_radios_and_groups_them_by_band() {
        let plan = Plan::of_nodes([
            (id(7), None),
            (id(1), Some(EudLink::Attached)),
            (id(4), None),
        ]);
        let expected = "\
# A skein-sim run's wmediumd (ADR-096): its radios' 04 §9 MACs, one medium per band.
# No links: each starts at wmediumd's default SNR until skein-sim sets it.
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
};
";
        assert_eq!(WmediumdConfig::of(&plan).to_string(), expected);
    }

    #[test]
    fn a_single_node_has_a_medium_of_one_station_per_band() {
        let config = WmediumdConfig::of(&Plan::of_nodes([(id(9), None)]));
        assert_eq!(config.media(), [vec![0], vec![1]]);
        assert!(config.to_string().contains("    ( 0 ),\n    ( 1 )\n"));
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
                    let expected = match band {
                        Band::Mesh24 => skein_common::identity::MacRole::Mesh24,
                        Band::Mesh5 => skein_common::identity::MacRole::Mesh5,
                    };
                    prop_assert_eq!(role, expected);
                    seen[index] = seen[index].saturating_add(1);
                }
            }
            prop_assert!(seen.iter().all(|&n| n == 1), "{:?}", seen);
        }
    }
}
