// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `sim-rng-v1` against the golden vectors of `tools/link-budget-reference`.

use serde_json::Value as Json;
use skein_common::testing::assert_text_forms;
use skein_common::testing::node_id;

use super::*;

const VECTORS: &str = include_str!("../../tests/fixtures/link-budget-v1.json");

fn vectors() -> Vec<Json> {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    assert_eq!(json["algorithm"], "sim-rng-v1");
    json["streams"].as_array().expect("streams").clone()
}

fn link(a: u8, b: u8) -> Link {
    Link::new(node_id(a), node_id(b)).expect("two nodes")
}

fn stream(case: &Json) -> Stream {
    let kind: PurposeKind = case["purpose"]
        .as_str()
        .expect("purpose")
        .parse()
        .expect("a purpose");
    let parts: Vec<u8> = case["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .map(|p| u8::try_from(p.as_u64().expect("part")).expect("a byte"))
        .collect();
    let purpose = match (kind, parts.as_slice()) {
        // ADR-101 item 5: the link's two node IDs, lower first.
        (PurposeKind::Shadowing, &[a, b]) => {
            let purpose = Purpose::Shadowing(link(a, b));
            assert_eq!(
                purpose.parts().as_ref(),
                [a, b],
                "the fixture lists the lower ID first"
            );
            purpose
        }
        (PurposeKind::Shadowing, other) => panic!("a link's parts are two IDs: {other:?}"),
        // ADR-121: the flow's index, u32 little-endian, then the node's ID.
        (PurposeKind::Traffic, &[b0, b1, b2, b3, id]) => {
            let purpose = Purpose::Traffic {
                flow: FlowIndex::from(u32::from_le_bytes([b0, b1, b2, b3])),
                node: node_id(id),
            };
            assert_eq!(purpose.parts().as_ref(), [b0, b1, b2, b3, id]);
            purpose
        }
        (PurposeKind::Traffic, other) => {
            panic!("a flow's node's parts are five bytes: {other:?}")
        }
        // ADR-195: the node's ID.
        (PurposeKind::Draw, &[id]) => {
            let purpose = Purpose::Draw(node_id(id));
            assert_eq!(purpose.parts().as_ref(), [id]);
            purpose
        }
        (PurposeKind::Draw, other) => panic!("a draw's parts are one ID: {other:?}"),
        (PurposeKind::Placement | PurposeKind::Mobility, other) => {
            panic!("the link budget's fixture has no placement or walk streams: {other:?}")
        }
    };
    Stream::new(Seed::from(case["seed"].as_u64().expect("seed")), purpose)
}

#[test]
fn the_keystream_matches_the_reference_across_blocks() {
    for case in vectors() {
        let mut stream = stream(&case);
        let words: Vec<u64> = (0..20).map(|_| u64::from(stream.next_word())).collect();
        let expected: Vec<u64> = case["words"]
            .as_array()
            .expect("words")
            .iter()
            .map(|w| w.as_u64().expect("word"))
            .collect();
        assert_eq!(words, expected, "{}", case["seed"]);
    }
}

#[test]
fn uniforms_are_exactly_the_references() {
    for case in vectors() {
        let mut stream = stream(&case);
        // The reference gives each uniform as its number of 2^-53 steps: a decimal in JSON would
        // not parse back exactly.
        for steps in case["uniformSteps"].as_array().expect("uniform steps") {
            let steps = steps.as_u64().expect("steps");
            let (high, low) = (
                u32::try_from(steps >> 32).expect("21 bits"),
                u32::try_from(steps & 0xFFFF_FFFF).expect("32 bits"),
            );
            let expected = (f64::from(high) * WORD_SPAN + f64::from(low)) * UNIFORM_STEP;
            #[expect(
                clippy::float_cmp,
                reason = "multiples of 2^-53 below 1: exact on both sides"
            )]
            let same = stream.uniform() == expected;
            assert!(same, "{}", case["seed"]);
        }
    }
}

#[test]
fn a_score_is_two_words_the_first_high() {
    for case in vectors() {
        let words: Vec<u64> = case["words"]
            .as_array()
            .expect("words")
            .iter()
            .map(|w| w.as_u64().expect("word"))
            .collect();
        let mut stream = stream(&case);
        assert_eq!(
            stream.score(),
            words[0] << 32 | words[1],
            "{}",
            case["seed"]
        );
        assert_eq!(
            stream.score(),
            words[2] << 32 | words[3],
            "{}",
            case["seed"]
        );
    }
}

#[test]
fn scores_are_the_references() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    for case in json["draws"].as_array().expect("draws") {
        let seed = Seed::from(case["seed"].as_u64().expect("seed"));
        let members = case["members"].as_array().expect("members");
        let scores = case["scores"].as_array().expect("scores");
        assert_eq!(members.len(), scores.len());
        for (member, score) in members.iter().zip(scores) {
            let id = u8::try_from(member.as_u64().expect("an ID")).expect("a byte");
            let drawn = Stream::new(seed, Purpose::Draw(node_id(id))).score();
            assert_eq!(drawn, score.as_u64().expect("a score"), "{case}");
        }
    }
}

#[test]
fn a_normal_draw_matches_the_reference() {
    for case in vectors() {
        let expected = case["normal"].as_f64().expect("normal");
        let drawn = stream(&case).standard_normal();
        // ln and cos come from the platform's libm on both sides.
        assert!((drawn - expected).abs() < 1e-12, "{drawn} vs {expected}");
    }
}

#[test]
fn every_purpose_seed_and_link_has_a_stream_of_its_own() {
    let first =
        |seed: u64, link: Link| Stream::new(Seed::from(seed), Purpose::Shadowing(link)).next_word();
    let words = [
        first(7, link(1, 4)),
        first(8, link(1, 4)),
        first(7, link(1, 5)),
        first(7, link(2, 4)),
    ];
    // A link is the same from either end.
    assert_eq!(first(7, link(4, 1)), words[0]);
    for (i, a) in words.iter().enumerate() {
        for b in &words[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn draws_are_spread_as_a_standard_normal() {
    // 10 000 draws from as many streams: the sample mean is within 4 standard errors of 0 (0.04),
    // the standard deviation within 0.03 of 1, and about 15.9 % fall below -1.
    let draws: Vec<f64> = (0..10_000_u64)
        .map(|seed| Stream::new(Seed::from(seed), Purpose::Shadowing(link(1, 2))).standard_normal())
        .collect();
    let n = 10_000.0;
    let mean = draws.iter().sum::<f64>() / n;
    let deviation = (draws.iter().map(|z| (z - mean).powi(2)).sum::<f64>() / n).sqrt();
    let below = draws.iter().filter(|&&z| z < -1.0).count();
    assert!(mean.abs() < 0.04, "{mean}");
    assert!((deviation - 1.0).abs() < 0.03, "{deviation}");
    assert!((1_450..1_730).contains(&below), "{below}");
}

#[test]
fn a_purpose_is_named_in_the_key_by_its_text_form() {
    assert_text_forms::<PurposeKind>(&["shadowing", "placement", "mobility", "traffic", "draw"]);
    assert_eq!(
        Purpose::Shadowing(link(3, 1)).kind(),
        PurposeKind::Shadowing
    );
    assert_eq!(
        Purpose::Placement(node_id(7)).kind(),
        PurposeKind::Placement
    );
    assert_eq!(Purpose::Mobility(node_id(7)).kind(), PurposeKind::Mobility);
    // A node's purposes key on its ID alone; a link's on its two.
    assert_eq!(Purpose::Mobility(node_id(7)).parts().as_ref(), [7]);
    assert_eq!(Purpose::Shadowing(link(3, 1)).parts().as_ref(), [1, 3]);
}
