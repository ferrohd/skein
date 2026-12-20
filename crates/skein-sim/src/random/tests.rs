// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of `sim-rng-v1` against the golden vectors of `tools/link-budget-reference`.

use serde_json::Value as Json;

use super::*;

const VECTORS: &str = include_str!("../../tests/fixtures/link-budget-v1.json");

fn vectors() -> Vec<Json> {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    assert_eq!(json["algorithm"], "sim-rng-v1");
    json["streams"].as_array().expect("streams").clone()
}

fn stream(case: &Json) -> Stream {
    assert_eq!(case["purpose"], "shadowing");
    let parts: Vec<u8> = case["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .map(|p| u8::try_from(p.as_u64().expect("part")).expect("a byte"))
        .collect();
    Stream::new(
        Seed::from(case["seed"].as_u64().expect("seed")),
        Purpose::Shadowing,
        &parts,
    )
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
fn a_normal_draw_matches_the_reference() {
    for case in vectors() {
        let expected = case["normal"].as_f64().expect("normal");
        let drawn = stream(&case).standard_normal();
        // ln and cos come from the platform's libm on both sides.
        assert!((drawn - expected).abs() < 1e-12, "{drawn} vs {expected}");
    }
}

#[test]
fn every_purpose_seed_and_part_has_a_stream_of_its_own() {
    let first = |seed: u64, parts: &[u8]| {
        Stream::new(Seed::from(seed), Purpose::Shadowing, parts).next_word()
    };
    let words = [
        first(7, &[1, 4]),
        first(8, &[1, 4]),
        first(7, &[4, 1]),
        first(7, &[1, 5]),
        first(7, &[1]),
    ];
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
        .map(|seed| Stream::new(Seed::from(seed), Purpose::Shadowing, &[1, 2]).standard_normal())
        .collect();
    let n = 10_000.0;
    let mean = draws.iter().sum::<f64>() / n;
    let deviation = (draws.iter().map(|z| (z - mean).powi(2)).sum::<f64>() / n).sqrt();
    let below = draws.iter().filter(|&&z| z < -1.0).count();
    assert!(mean.abs() < 0.04, "{mean}");
    assert!((deviation - 1.0).abs() < 0.03, "{deviation}");
    assert!((1_450..1_730).contains(&below), "{below}");
}
