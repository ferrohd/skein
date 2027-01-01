// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of wmediumd's configuration: its stations, its media, and the links it cuts, each with its
//! reason, which are exactly those skein-sim never sets.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use proptest::prelude::*;
use skein_common::identity::NodeId;
use skein_common::testing::node_id;
use skein_sim_model::link::CardedOutcome;
use skein_sim_model::scenario::ImageConfig;
use skein_sim_model::testing::static_node;

use super::*;
use crate::testbed::air::LinkUpdates;
use crate::testbed::fakes::{run, walker};
use crate::testbed::wserver::LinkUpdate;

/// Node `n`'s `[[nodes]]` table, `50·n` m east, with `settings` as its `[nodes.settings]`.
fn node(n: u8, settings: &str) -> String {
    format!(
        "{}[nodes.settings]\n{settings}",
        static_node(n, f64::from(n) * 50.0)
    )
}

/// The links of `file` as wmediumd reads them, `(from, to, SNR)`, and the reason each one's
/// comment gives.
fn links_in(file: &str) -> Vec<(usize, usize, i32, Cut)> {
    let (_, links) = file.split_once("  links = (\n").expect("a links list");
    let (links, _) = links.split_once("  );").expect("the list's end");
    links
        .lines()
        .map(|line| {
            let (link, reason) = line.split_once(" # ").expect("a link and its reason");
            let link = link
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
                reason.parse().expect("a reason"),
            )
        })
        .collect()
}

#[test]
fn the_file_cuts_across_bands_to_a_band_that_is_down_and_between_channels_each_with_its_reason() {
    // Node 2 flies (`uas`: its mesh5 is down); node 3's mesh "b" puts its mesh5 on another pair
    // than mesh "a"'s 132+136.
    let run = run(&[
        node(1, ""),
        node(2, "node.mounting = \"uas\"\n"),
        node(3, "mesh.name = \"b\"\n"),
    ]
    .concat());
    let expected = "\
# A skein-sim run's wmediumd (ADR-096): its radios' 04 §9 MACs, one medium per band.
# Cut for the run, each with its reason: every link skein-sim never sets (ADR-125,
# ADR-130). The others start at wmediumd's default SNR until skein-sim sets them.
ifaces :
{
  ids = [
    \"02:73:00:01:00:24\",
    \"02:73:00:01:00:05\",
    \"02:73:00:02:00:24\",
    \"02:73:00:02:00:05\",
    \"02:73:00:03:00:24\",
    \"02:73:00:03:00:05\"
  ];
  medium_array = (
    ( 0, 2, 4 ),
    ( 1, 3, 5 )
  );
  links = (
    (0, 1, -10), # across-bands
    (0, 3, -10), # across-bands
    (0, 5, -10), # across-bands
    (1, 2, -10), # across-bands
    (1, 3, -10), # band-down
    (1, 4, -10), # across-bands
    (1, 5, -10), # other-channel
    (2, 3, -10), # across-bands
    (2, 5, -10), # across-bands
    (3, 4, -10), # across-bands
    (3, 5, -10), # band-down
    (4, 5, -10) # across-bands
  );
};
";
    assert_eq!(
        WmediumdConfig::of(&Plan::of_run(&run, &ImageConfig::reference())).to_string(),
        expected
    );
}

#[test]
fn a_single_node_has_a_medium_of_one_station_per_band_and_its_two_radios_cut() {
    // No link plan: both bands down, but a node's own pair is across bands first.
    let config = WmediumdConfig::of(&Plan::of_nodes([(node_id(9), None)]));
    let media: Vec<(Band, Vec<StationIndex>)> = config
        .media()
        .map(|(band, stations)| (band, stations.collect()))
        .collect();
    assert_eq!(
        media,
        [
            (Band::Mesh24, vec![StationIndex(0)]),
            (Band::Mesh5, vec![StationIndex(1)])
        ]
    );
    let file = config.to_string();
    assert!(file.contains("    ( 0 ),\n    ( 1 )\n"), "{file}");
    assert_eq!(links_in(&file), [(0, 1, -10, Cut::AcrossBands)]);
}

#[test]
fn a_cuts_text_form_is_the_comment_of_its_link() {
    skein_common::testing::assert_text_forms::<Cut>(&[
        "across-bands",
        "band-down",
        "other-channel",
    ]);
}

/// What a node's settings do to its bands, in the property test of the cuts.
#[derive(Debug, Clone, Copy)]
enum Bands {
    /// On the ground: both run.
    Both,
    /// `uas`: its `mesh5` is down (A4).
    NoMesh5,
    /// A 30-dBi antenna on `mesh24`, above its 20-dBm EIRP limit: `mesh24` is down (A16).
    NoMesh24,
}

impl Bands {
    /// Its `[nodes.settings]` lines.
    const fn settings(self) -> &'static str {
        match self {
            Self::Both => "",
            Self::NoMesh5 => "node.mounting = \"uas\"\n",
            Self::NoMesh24 => "radio.mesh24.antenna_gain_dbi = 30\n",
        }
    }

    /// Whether `band` runs.
    const fn runs(self, band: Band) -> bool {
        match (self, band) {
            (Self::NoMesh5, Band::Mesh5) | (Self::NoMesh24, Band::Mesh24) => false,
            (Self::Both, Band::Mesh24 | Band::Mesh5)
            | (Self::NoMesh5, Band::Mesh24)
            | (Self::NoMesh24, Band::Mesh5) => true,
        }
    }
}

/// A node of the property test: its bands, its mesh name and whether it walks.
type NodeCase = (Bands, &'static str, bool);

fn node_case() -> impl Strategy<Value = NodeCase> {
    (
        prop_oneof![
            Just(Bands::Both),
            Just(Bands::NoMesh5),
            Just(Bands::NoMesh24)
        ],
        // "a" and "b" give different mesh5 pairs; "c" either's, or the third.
        prop::sample::select(&["a", "b", "c"][..]),
        any::<bool>(),
    )
}

proptest! {
    #[test]
    fn every_station_is_in_the_one_medium_of_its_band(
        ids in prop::collection::btree_set(1..=254_u8, 1..=50),
    ) {
        let plan = Plan::of_nodes(ids.iter().map(|&n| (node_id(n), None)));
        let config = WmediumdConfig::of(&plan);
        let addresses: Vec<MacAddress> = config.stations().collect();
        prop_assert_eq!(addresses.len(), ids.len().saturating_mul(2));
        let mut seen = vec![0_u8; addresses.len()];
        let bands: Vec<Band> = config.media().map(|(band, _)| band).collect();
        prop_assert_eq!(bands, Band::VARIANTS, "a medium per band, in their order");
        for (band, medium) in config.media() {
            for index in medium.map(StationIndex::get) {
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
    fn a_pair_is_cut_for_its_reason_iff_skein_sim_never_sets_it(
        nodes in prop::collection::btree_map(1..=254_u8, node_case(), 1..=10),
    ) {
        let mut scenario = String::new();
        for (&n, &(bands, mesh, walks)) in &nodes {
            scenario += &if walks { walker(n) } else { static_node(n, f64::from(n) * 10.0) };
            scenario += "[nodes.settings]\n";
            scenario += bands.settings();
            scenario += "mesh.name = \"";
            scenario += mesh;
            scenario += "\"\n";
        }
        let run = run(&scenario);
        let config = WmediumdConfig::of(&Plan::of_run(&run, &ImageConfig::reference()));
        let file = config.to_string();
        let stations: Vec<MacAddress> = config.stations().collect();
        let radio = |index: usize| {
            MacAddress::decode(stations[index])
                .and_then(|(node, role)| Some((node, role.band()?)))
                .expect("a radio's MAC")
        };
        // The link plan's own word on the channels of two radios whose bands run.
        let links = crate::testbed::air::tests::plan(&run);
        let other_channel: BTreeSet<(Band, NodeId, NodeId)> = links
            .at(Duration::ZERO)
            .rows
            .iter()
            .filter(|row| matches!(row.outcome, CardedOutcome::OtherChannel))
            .map(|row| (row.band, row.from, row.to))
            .collect();

        let mut cut = BTreeMap::new();
        for (from, to, snr, reason) in links_in(&file) {
            // Plus wmediumd's −91 dBm noise, under −90 dBm (`CCA_THRESHOLD`): `deliver_frame`
            // sends no copy.
            prop_assert!(snr < 1, "({}, {}, {})", from, to, snr);
            prop_assert!(from < to && to < stations.len(), "({}, {}) of {}", from, to, stations.len());
            prop_assert!(cut.insert((from, to), reason).is_none(), "({}, {}) twice", from, to);
        }
        // What the scenario says of each band.
        let runs = |node: NodeId, band| nodes[&node.get()].0.runs(band);
        for from in 0..stations.len() {
            for to in from.saturating_add(1)..stations.len() {
                let ((a, band), (b, other)) = (radio(from), radio(to));
                let expected = if band != other {
                    Some(Cut::AcrossBands)
                } else if !runs(a, band) || !runs(b, band) {
                    Some(Cut::BandDown)
                } else if other_channel.contains(&(band, a, b)) {
                    Some(Cut::OtherChannel)
                } else {
                    None
                };
                prop_assert_eq!(cut.get(&(from, to)).copied(), expected, "({}, {})", from, to);
            }
        }

        // skein-sim sets both directions of every other pair before the boot, and never a cut
        // pair: through the walkers' moves and a node's power cycle.
        let index: BTreeMap<MacAddress, usize> = stations.iter().copied().zip(0..).collect();
        let ends = |update: &LinkUpdate| {
            let (from, to) = update.direction();
            (index[&from], index[&to])
        };
        let never_set = |(from, to): (usize, usize)| cut.contains_key(&(from.min(to), from.max(to)));
        let mut updates = LinkUpdates::new(links);
        let first: BTreeSet<(usize, usize)> =
            updates.changes_at(Duration::ZERO).iter().map(ends).collect();
        let every_other: BTreeSet<(usize, usize)> = (0..stations.len())
            .flat_map(|from| (0..stations.len()).map(move |to| (from, to)))
            .filter(|&(from, to)| from != to && !never_set((from, to)))
            .collect();
        prop_assert_eq!(first, every_other);
        let first_node = nodes.keys().next().map(|&n| node_id(n)).expect("a node");
        for s in [10, 20, 30, 40] {
            match s {
                10 => updates.power_off(first_node),
                30 => updates.power_on(first_node),
                _ => {}
            }
            for update in updates.changes_at(Duration::from_secs(s)) {
                prop_assert!(!never_set(ends(&update)), "{} s: {:?}", s, update);
            }
        }
    }
}
