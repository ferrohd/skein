// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the node-ID suggestion `node-id-v1`: the machine ID and the SoC unique ID it is
//! derived from, and golden vectors from the independent Python reference
//! (`tools/node-id-reference`, kept current by `checks.rust-fixtures`).

use std::collections::BTreeSet;

use proptest::prelude::*;
use rstest::rstest;
use serde_json::Value as Json;
use skein_common::testing::assert_text_forms;

use super::*;
use crate::fixtures::NODE_ID_V1_JSON;

/// A valid machine ID.
const MACHINE_ID: &str = "0123456789abcdef0123456789abcdef";

#[rstest]
#[case::the_digits(MACHINE_ID.to_owned(), Ok(()))]
#[case::a_newline(format!("{MACHINE_ID}\n"), Ok(()))]
#[case::two_newlines(format!("{MACHINE_ID}\n\n"), Err(MachineIdErrorKind::Malformed))]
#[case::a_crlf(format!("{MACHINE_ID}\r\n"), Err(MachineIdErrorKind::Malformed))]
#[case::a_leading_space(format!(" {MACHINE_ID}"), Err(MachineIdErrorKind::Malformed))]
#[case::uppercase(MACHINE_ID.to_uppercase(), Err(MachineIdErrorKind::Malformed))]
#[case::a_digit_short(MACHINE_ID[..31].to_owned(), Err(MachineIdErrorKind::Malformed))]
#[case::a_digit_too_many(format!("{MACHINE_ID}0"), Err(MachineIdErrorKind::Malformed))]
#[case::a_uuid(
    "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
    Err(MachineIdErrorKind::Malformed)
)]
#[case::a_letter_past_f(format!("{}g", &MACHINE_ID[..31]), Err(MachineIdErrorKind::Malformed))]
#[case::empty(String::new(), Err(MachineIdErrorKind::Malformed))]
#[case::uninitialized_with_a_newline(
    "uninitialized\n".to_owned(),
    Err(MachineIdErrorKind::Uninitialized)
)]
#[case::uninitialized("uninitialized".to_owned(), Err(MachineIdErrorKind::Uninitialized))]
#[case::all_zeros("0".repeat(32), Err(MachineIdErrorKind::AllZero))]
fn machine_ids_are_32_lowercase_hex_digits(
    #[case] content: String,
    #[case] expected: Result<(), MachineIdErrorKind>,
) {
    let parsed = MachineId::from_file_content(content.as_bytes());
    assert_eq!(
        parsed.as_ref().map(|_| ()).map_err(MachineIdError::kind),
        expected
    );
}

#[test]
fn a_machine_id_errors_kinds_keep_their_labels() {
    assert_text_forms::<MachineIdErrorKind>(&[
        "machine-id-io",
        "machine-id-uninitialized",
        "machine-id-malformed",
        "machine-id-zero",
    ]);
    assert_eq!(
        "machine-id-nope"
            .parse::<MachineIdErrorKind>()
            .map_err(|e| e.to_string()),
        Err(r#"unknown machine ID error kind "machine-id-nope""#.to_owned())
    );
}

#[test]
fn a_machine_id_parses_from_its_digits() {
    let id: MachineId = MACHINE_ID.parse().expect("valid");
    assert_eq!(hex::encode(id.bytes()), MACHINE_ID);
}

#[test]
fn read_machine_id_reads_the_file_and_keeps_io_errors() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    let path = dir.join("machine-id");
    std::fs::write(&path, "4c4c4544003910808054b4c04f4b3232\n").expect("write");
    let id = read_machine_id(&path).expect("valid file");
    assert_eq!(hex::encode(id.bytes()), "4c4c4544003910808054b4c04f4b3232");
    let missing = read_machine_id(&dir.join("absent")).expect_err("no file");
    assert_eq!(missing.kind(), MachineIdErrorKind::Io);
    assert!(std::error::Error::source(&missing).is_some());
}

#[test]
fn soc_uids_are_never_empty() {
    assert_eq!(SocUid::try_from(Vec::new()), Err(SocUidError));
    let uid = SocUid::try_from(vec![0x0b, 0x54]).expect("non-empty");
    assert_eq!(uid.bytes(), [0x0b, 0x54]);
}

#[test]
fn golden_vectors_of_the_python_reference_match() {
    let vectors: Json = serde_json::from_str(NODE_ID_V1_JSON).expect("fixture is JSON");
    assert_eq!(vectors["algorithm"], "node-id-v1");
    let cases = vectors["cases"].as_array().expect("cases");
    let mut ends = BTreeSet::new();
    for case in cases {
        let input = case["input"].as_str().expect("input");
        let hardware = match case["kind"].as_str().expect("kind") {
            "machine-id" => HardwareId::Machine(input.parse().expect("valid machine ID")),
            "soc-uid" => HardwareId::Soc(
                SocUid::try_from(hex::decode(input).expect("hex")).expect("non-empty"),
            ),
            other => panic!("unknown kind {other}"),
        };
        let expected = u8::try_from(case["nodeId"].as_u64().expect("nodeId")).expect("u8");
        assert_eq!(
            hex::encode(hardware.bytes()),
            case["hardwareHex"].as_str().expect("hardwareHex"),
            "{input}"
        );
        assert_eq!(suggest(&hardware).get(), expected, "{input}");
        ends.insert(expected);
    }
    assert!(
        ends.contains(&1) && ends.contains(&254),
        "the vectors cover both ends"
    );
}

/// χ² critical value for 253 degrees of freedom at α = 0.001 (Wilson–Hilferty: 328.3).
const CHI2_CRITICAL_DF253: f64 = 328.3;

#[test]
fn suggestions_are_uniform_over_many_machine_ids() {
    const PER_ID: u32 = 200;
    let samples = 254 * PER_ID;
    let mut counts = [0u32; 254];
    for i in 0..samples {
        let id: MachineId = format!("{:032x}", 0x5eed_0000_u64 + u64::from(i))
            .parse()
            .expect("valid machine ID");
        counts[usize::from(suggest(&HardwareId::Machine(id)).get() - 1)] += 1;
    }
    let expected = f64::from(PER_ID);
    let chi2: f64 = counts
        .iter()
        .map(|&c| (f64::from(c) - expected).powi(2) / expected)
        .sum();
    assert!(chi2 < CHI2_CRITICAL_DF253, "χ² = {chi2:.1}");
}

proptest! {
    #[test]
    fn machine_id_text_round_trips(bytes: [u8; 16]) {
        prop_assume!(bytes != [0; 16]);
        let text = hex::encode(bytes);
        let id: MachineId = text.parse().expect("valid");
        prop_assert_eq!(id.bytes(), &bytes);
    }

    /// No input makes hex panic, which we rely on (ADR-081). Random input is rarely decoded past
    /// its first pair of digits; text of hex digits and a few others gets further.
    #[test]
    fn any_content_is_a_machine_id_or_refused(
        text: String,
        bytes: Vec<u8>,
        digits in "[0-9a-fg+]{30,34}\n?",
    ) {
        for content in [text.as_bytes(), &bytes, digits.as_bytes()] {
            #[expect(clippy::let_underscore_must_use, reason = "only that it returns is tested")]
            let _ = MachineId::from_file_content(content);
        }
    }
}
