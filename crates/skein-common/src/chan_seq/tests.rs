// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `chan-seq-v1`: RFC 8439 keystream layout, golden vectors from the independent Python
//! reference (`tools/chan-seq-reference`, kept current by `checks.rust-fixtures`), exact
//! uniformity of the shuffle, and χ² uniformity over many mesh IDs (V-REG-14, A-REG-2).
#![expect(
    clippy::arithmetic_side_effects,
    reason = "counts of test samples; an overflow would fail the test"
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::num::NonZeroU32;

use proptest::prelude::*;
use serde_json::Value as Json;
use strum::VariantArray;

use super::v1::{Keystream, Seed, WordSource, shuffle, uniform_below};
use super::*;
use crate::config::MeshName;
use crate::name::assert_text_forms;
use crate::regulatory::Channel5;

const VECTORS: &str = include_str!("../../tests/fixtures/chan-seq-v1.json");

/// A word source that replays the given words, for tests of the sampler and the shuffle.
struct Scripted<'a>(std::iter::Copied<std::slice::Iter<'a, u32>>);

impl<'a> Scripted<'a> {
    fn new(words: &'a [u32]) -> Self {
        Self(words.iter().copied())
    }

    fn remaining(&self) -> usize {
        self.0.len()
    }
}

impl WordSource for Scripted<'_> {
    fn next_word(&mut self) -> u32 {
        self.0.next().expect("the test supplies enough words")
    }
}

/// A word source that repeats the given (non-empty) words forever.
struct Cycle(std::iter::Cycle<std::vec::IntoIter<u32>>);

impl WordSource for Cycle {
    fn next_word(&mut self) -> u32 {
        self.0
            .next()
            .expect("a cycle over a non-empty list never ends")
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").expect("writing to a String cannot fail");
        out
    })
}

fn pair(primary: u64, secondary: u64) -> Pair40 {
    let channel = |n| Channel5::try_from(n).expect("test channel in range");
    Pair40::try_from([channel(primary), channel(secondary)]).expect("valid test pair")
}

fn pairs(list: &[(u64, u64)]) -> AllowedPairs {
    AllowedPairs::try_from(list.iter().map(|&(p, s)| pair(p, s)).collect::<Vec<_>>())
        .expect("valid list")
}

fn mesh_id(name: &str) -> MeshId {
    MeshName::try_from(name.to_owned())
        .expect("valid mesh name")
        .mesh_id()
}

const ETSI: [(u64, u64); 3] = [(100, 104), (108, 112), (132, 136)];

fn sequence_of(name: &str, list: &[(u64, u64)]) -> Vec<Pair40> {
    pair_sequence(ChanSeqAlgorithm::V1, &mesh_id(name), &pairs(list))
        .iter()
        .collect()
}

#[test]
fn rfc_8439_zero_key_vectors_fix_the_keystream_layout() {
    // RFC 8439 Appendix A.1, test vectors #1 (counter 0) and #2 (counter 1): all-zero key and
    // nonce, i.e. exactly the chan-seq-v1 layout; the words are the final ChaCha states.
    let expected: [u32; 32] = [
        0xade0_b876,
        0x903d_f1a0,
        0xe56a_5d40,
        0x28bd_8653,
        0xb819_d2bd,
        0x1aed_8da0,
        0xccef_36a8,
        0xc70d_778b,
        0x7c59_41da,
        0x8d48_5751,
        0x3fe0_2477,
        0x374a_d8b8,
        0xf4b8_436a,
        0x1ca1_1815,
        0x69b6_87c3,
        0x8665_eeb2,
        0xbee7_079f,
        0x7a38_5155,
        0x7c97_ba98,
        0x0d08_2d73,
        0xa029_0fcb,
        0x6965_e348,
        0x3e53_c612,
        0xed7a_ee32,
        0x7621_b729,
        0x434e_e69c,
        0xb033_71d5,
        0xd539_d874,
        0x281f_ed31,
        0x45fb_0a51,
        0x1f0a_e1ac,
        0x6f4d_794b,
    ];
    let mut keystream = Keystream::new(Seed::from_bytes([0; 32]).as_bytes());
    let words: Vec<u32> = (0..32).map(|_| keystream.next_word()).collect();
    assert_eq!(words, expected);
}

#[test]
fn golden_vectors_of_the_python_reference_match() {
    let vectors: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    assert_eq!(vectors["algorithm"], ChanSeqAlgorithm::V1.to_string());
    let cases = vectors["cases"].as_array().expect("cases");
    assert_ne!(cases, &Vec::<Json>::new(), "the fixture has cases");
    for case in cases {
        let name = case["meshName"].as_str().expect("meshName");
        let id = mesh_id(name);
        assert_eq!(
            hex(id.as_bytes()),
            case["meshIdHex"],
            "{name}: mesh ID bytes"
        );

        let seed = Seed::derive(&id);
        assert_eq!(hex(seed.as_bytes()), case["seed"], "{name}: seed");

        let mut keystream = Keystream::new(seed.as_bytes());
        let first_words: Vec<Json> = (0..8).map(|_| Json::from(keystream.next_word())).collect();
        assert_eq!(
            Json::from(first_words),
            case["firstWords"],
            "{name}: keystream"
        );

        let list: Vec<(u64, u64)> = case["pairs"]
            .as_array()
            .expect("pairs")
            .iter()
            .map(|p| {
                (
                    p[0].as_u64().expect("primary"),
                    p[1].as_u64().expect("secondary"),
                )
            })
            .collect();
        let sequence: Vec<Json> = sequence_of(name, &list)
            .iter()
            .map(|p| Json::from(vec![p.primary().number(), p.secondary().number()]))
            .collect();
        assert_eq!(
            Json::from(sequence),
            case["sequence"],
            "{name} over {list:?}: sequence"
        );
    }
}

#[test]
fn rejected_words_are_skipped_and_others_used_modulo_the_bound() {
    // (bound, words, expected value, words left over)
    let cases: [(u32, &[u32], u32, usize); 6] = [
        (1, &[0xffff_ffff], 0, 0),
        // 2^32 mod 3 = 1: only 0xffffffff is rejected.
        (3, &[0xffff_ffff, 5], 2, 0),
        (3, &[0xffff_fffe, 9], 2, 1),
        // A power of two divides 2^32: nothing is rejected.
        (4, &[0xffff_ffff, 1], 3, 1),
        // 2^32 mod 6 = 4: the top four words are rejected.
        (6, &[0xffff_fffc, 0xffff_ffff, 7], 1, 0),
        (6, &[0xffff_fffb], 0xffff_fffb % 6, 0),
    ];
    for (bound, words, expected, left) in cases {
        let mut source = Scripted::new(words);
        let bound_nz = NonZeroU32::new(bound).expect("non-zero bound");
        assert_eq!(
            uniform_below(bound_nz, &mut source),
            expected,
            "bound {bound}, words {words:x?}"
        );
        assert_eq!(
            source.remaining(),
            left,
            "bound {bound}, words {words:x?}: words consumed"
        );
    }
}

/// Every combination of drawn positions gives a different order, so with uniform draws every
/// order is exactly equally likely (n! orders for n! combinations).
#[test]
fn every_choice_of_positions_gives_a_distinct_order() {
    for n in [3usize, 4] {
        let start = NonEmpty::try_from_vec((0..n).collect::<Vec<_>>()).expect("non-empty");
        // Draws happen for bounds n, n−1, …, 2; word w is used as w (no rejection below 2^32 − 4).
        let mut choices: Vec<Vec<u32>> = vec![Vec::new()];
        for bound in (2..=u32::try_from(n).expect("small n")).rev() {
            choices = choices
                .into_iter()
                .flat_map(|prefix| (0..bound).map(move |j| [prefix.clone(), vec![j]].concat()))
                .collect();
        }
        let orders: BTreeMap<Vec<usize>, Vec<u32>> = choices
            .into_iter()
            .map(|words| {
                let mut list = start.clone();
                shuffle(&mut list, &mut Scripted::new(&words));
                (list.into_iter().collect(), words)
            })
            .collect();
        let factorial: usize = (1..=n).product();
        assert_eq!(
            orders.len(),
            factorial,
            "{n} items: every order reached exactly once"
        );
    }
}

#[test]
fn the_sequence_reorders_the_allowed_pairs() {
    let allowed = pairs(&ETSI);
    let sequence = pair_sequence(ChanSeqAlgorithm::V1, &mesh_id("alpha"), &allowed);
    assert_eq!(sequence.algorithm(), ChanSeqAlgorithm::V1);
    assert_eq!(sequence.count(), allowed.count());
    assert_eq!(sequence.iter().next(), Some(sequence.operating()));
    assert_eq!(
        sequence.iter().skip(1).collect::<Vec<_>>(),
        sequence.moves()
    );
    let mut sorted: Vec<Pair40> = sequence.iter().collect();
    sorted.sort_unstable();
    assert_eq!(sorted, allowed.iter().collect::<Vec<_>>());
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn algorithm_index(algorithm: ChanSeqAlgorithm) -> usize {
    match algorithm {
        ChanSeqAlgorithm::V1 => 0,
    }
}

#[test]
fn algorithm_names_round_trip() {
    for (i, &algorithm) in ChanSeqAlgorithm::VARIANTS.iter().enumerate() {
        assert_eq!(
            algorithm_index(algorithm),
            i,
            "ChanSeqAlgorithm::VARIANTS order"
        );
    }
    assert_text_forms::<ChanSeqAlgorithm>(&["chan-seq-v1"]);
    assert!("chan-seq-v2".parse::<ChanSeqAlgorithm>().is_err());
}

/// Upper critical values of the χ² distribution at α = 0.001 for 2, 5 and 23 degrees of freedom
/// (NIST/SEMATECH e-Handbook of Statistical Methods, table 1.3.6.7.4).
const CHI2_CRITICAL_DF2: f64 = 13.816;
const CHI2_CRITICAL_DF5: f64 = 20.515;
const CHI2_CRITICAL_DF23: f64 = 49.728;
/// Mesh IDs per χ² test: about 10 000 per order for three pairs.
const SAMPLES: u32 = 60_000;

/// Pearson's χ² statistic against equal expected counts.
fn chi_square(counts: &[u32]) -> f64 {
    let total: u32 = counts.iter().sum();
    let categories = u32::try_from(counts.len()).expect("few categories");
    let expected = f64::from(total) / f64::from(categories);
    counts
        .iter()
        .map(|&c| (f64::from(c) - expected).powi(2) / expected)
        .sum()
}

/// How often each order and each operating pair occurs over `SAMPLES` mesh IDs.
fn tally(order_of: impl Fn(&MeshId) -> Vec<Pair40>) -> (Vec<u32>, Vec<u32>) {
    let mut orders: BTreeMap<Vec<Pair40>, u32> = BTreeMap::new();
    let mut firsts: BTreeMap<Pair40, u32> = BTreeMap::new();
    for i in 0..SAMPLES {
        let order = order_of(&mesh_id(&format!("chi2-{i}")));
        *firsts.entry(order[0]).or_default() += 1;
        *orders.entry(order).or_default() += 1;
    }
    (
        orders.into_values().collect(),
        firsts.into_values().collect(),
    )
}

#[test]
fn operating_pairs_and_orders_are_uniform_over_many_meshes() {
    let allowed = pairs(&ETSI);
    let (orders, firsts) = tally(|id| {
        pair_sequence(ChanSeqAlgorithm::V1, id, &allowed)
            .iter()
            .collect()
    });
    assert_eq!(
        firsts.len(),
        3,
        "every pair is the operating pair of some mesh"
    );
    assert_eq!(orders.len(), 6, "every order occurs");
    let (first_chi2, order_chi2) = (chi_square(&firsts), chi_square(&orders));
    assert!(
        first_chi2 < CHI2_CRITICAL_DF2,
        "operating pair χ² = {first_chi2:.2}, counts {firsts:?}"
    );
    assert!(
        order_chi2 < CHI2_CRITICAL_DF5,
        "order χ² = {order_chi2:.2}, counts {orders:?}"
    );

    let four = pairs(&[(36, 40), (44, 48), (52, 56), (60, 64)]);
    let (orders, _) = tally(|id| {
        pair_sequence(ChanSeqAlgorithm::V1, id, &four)
            .iter()
            .collect()
    });
    assert_eq!(orders.len(), 24, "every order of four pairs occurs");
    let chi2 = chi_square(&orders);
    assert!(chi2 < CHI2_CRITICAL_DF23, "four-pair order χ² = {chi2:.2}");
}

/// The test above can fail: a classic biased shuffle (swap each position with any position) on
/// the same keystream is far outside the critical value (expected χ² ≈ 740 here).
#[test]
fn the_uniformity_test_detects_a_biased_shuffle() {
    let allowed = pairs(&ETSI);
    let (orders, _) = tally(|id| {
        let mut items: Vec<Pair40> = allowed.iter().collect();
        let mut words = Keystream::new(Seed::derive(id).as_bytes());
        let bound = NonZeroU32::new(3).expect("non-zero");
        for i in 0..items.len() {
            let j = usize::try_from(uniform_below(bound, &mut words)).expect("below 3");
            items.swap(i, j);
        }
        items
    });
    let chi2 = chi_square(&orders);
    assert!(
        chi2 > CHI2_CRITICAL_DF5,
        "biased shuffle χ² = {chi2:.2} must exceed the critical value"
    );
}

proptest! {
    /// Whatever the words, the shuffle returns the same items in some order, the same way every time.
    #[test]
    fn the_shuffle_is_a_deterministic_permutation(
        items in prop::collection::vec(any::<u16>(), 1..12),
        words in prop::collection::vec(any::<u32>(), 1..32),
    ) {
        let list = NonEmpty::try_from_vec(items.clone()).expect("non-empty");
        let run = || {
            let mut shuffled = list.clone();
            shuffle(&mut shuffled, &mut Cycle(words.clone().into_iter().cycle()));
            shuffled.into_iter().collect::<Vec<_>>()
        };
        let once = run();
        prop_assert_eq!(&once, &run());
        let (mut a, mut b) = (once, items);
        a.sort_unstable();
        b.sort_unstable();
        prop_assert_eq!(a, b);
    }

    /// The order in which the pairs are listed never changes the sequence (canonical order).
    #[test]
    fn listing_order_does_not_matter(name in "[a-z0-9-]{1,26}", rotation in 0usize..3, reverse: bool) {
        let mut list = ETSI.to_vec();
        list.rotate_left(rotation);
        if reverse {
            list.reverse();
        }
        prop_assert_eq!(sequence_of(&name, &list), sequence_of(&name, &ETSI));
    }
}
