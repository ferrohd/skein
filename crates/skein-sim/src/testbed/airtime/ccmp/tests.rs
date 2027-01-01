// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of CCMP's counter mode against IEEE 802.11's test vector and the independent reference's
//! frames.

use proptest::prelude::*;
use rstest::rstest;
use serde::Deserialize;

use super::*;
use crate::testbed::airtime::frame::{Body, DataFrame};
use crate::testbed::airtime::payload;
use crate::testbed::airtime::record::MAX_PREFIX;

/// IEEE Std 802.11-2012 M.6.4's CCMP test vector (802.11-2020 J.6.4, the same; hostap carries its
/// inputs in `wlantest/test_vectors.c`): a data frame without `QoS` from 50:30:f1:84:44:08, its
/// header, CCMP header, ciphertext and MIC.
const VECTOR_KEY: &str = "c97c1f67ce371185514a8a19f2bdd52f";
const VECTOR_FRAME: &str = "08 48 c3 2c 0f d2 e1 28 a5 7c 50 30 f1 84 44 08 ab ae a5 b8 fc ba 80 33 \
                            0c e7 00 20 76 97 03 b5 \
                            f3 d0 a2 fe 9a 3d bf 23 42 a6 43 e4 32 46 e8 0c 3c 04 d0 19 \
                            78 45 ce 0b 16 f9 76 23";
const VECTOR_PLAINTEXT: &str = "f8 ba 1a 55 d0 2f 85 ae 96 7b b6 2f b6 cd a8 eb 7e 78 a0 50";

/// The bytes of a vector as the standard prints them, a space between each two.
fn vector_bytes(vector: &str) -> Vec<u8> {
    hex::decode(vector.replace(' ', "")).expect("hex")
}

/// The vector's nonce: no priority, its transmitter and its PN.
fn vector_nonce() -> Nonce {
    Nonce {
        priority: Priority::NONE,
        transmitter: MacAddress::new([0x50, 0x30, 0xf1, 0x84, 0x44, 0x08]),
        pn: PacketNumber::new(0xb503_9776_e70c).expect("48 bits"),
    }
}

#[test]
fn the_standards_vector_decrypts_to_its_plaintext_whole_or_its_first_bytes() {
    let frame = vector_bytes(VECTOR_FRAME);
    let (header, rest) =
        CcmpHeader::parse(frame.get(24..).expect("a CCMP header")).expect("parsed");
    assert_eq!(
        header,
        CcmpHeader {
            key_id: KeyId::new(0).expect("ID"),
            pn: vector_nonce().pn,
        }
    );
    assert_eq!(rest, frame.get(32..).expect("the ciphertext and MIC"));
    let key = TemporalKey::from_hex(VECTOR_KEY).expect("a key");
    let nonce = vector_nonce();
    let ciphertext = frame.get(32..52).expect("the ciphertext");
    let plaintext = vector_bytes(VECTOR_PLAINTEXT);
    assert_eq!(decrypt(&key, nonce, ciphertext), plaintext);
    // A record's first bytes: the keystream does not depend on what follows.
    assert_eq!(
        decrypt(&key, nonce, ciphertext.get(..5).expect("5 bytes")),
        plaintext.get(..5).expect("5 bytes")
    );
}

/// Another transmitter, PN or priority than the vector's is another keystream.
#[rstest]
#[case::another_transmitter(Nonce {
    transmitter: MacAddress::new([0x50, 0x30, 0xf1, 0x84, 0x44, 0x09]),
    ..vector_nonce()
})]
#[case::another_pn(Nonce {
    pn: PacketNumber::new(vector_nonce().pn.get().saturating_add(1)).expect("48 bits"),
    ..vector_nonce()
})]
#[case::another_priority(Nonce {
    priority: Priority::of_qos_control(6),
    ..vector_nonce()
})]
fn the_standards_vector_with_another_nonce_is_another_keystream(#[case] other: Nonce) {
    let frame = vector_bytes(VECTOR_FRAME);
    let key = TemporalKey::from_hex(VECTOR_KEY).expect("a key");
    let ciphertext = frame.get(32..52).expect("the ciphertext");
    assert_ne!(
        decrypt(&key, other, ciphertext),
        vector_bytes(VECTOR_PLAINTEXT)
    );
}

#[rstest]
#[case::key_id_1_pn_0x0191(&[0x91, 0x01, 0, 0x60, 0, 0, 0, 0], Ok((1, 0x0191)))]
#[case::pn5_is_the_last_byte_and_the_highest(
    &[0, 0, 0, 0x20, 0, 0, 0, 0x80],
    Ok((0, 0x8000_0000_0000))
)]
#[case::every_bit_of_the_pn(
    &[0xff, 0xff, 0xff, 0xe0, 0xff, 0xff, 0xff, 0xff],
    Ok((3, 0xffff_ffff_ffff))
)]
#[case::no_ext_iv_weps_iv(&[1, 2, 3, 0x40, 0, 0, 0, 0], Err(NoCcmpHeader))]
#[case::short(&[0, 0, 0, 0x20], Err(NoCcmpHeader))]
fn a_ccmp_header_has_ext_iv_and_its_key_id_in_the_fourth_byte(
    #[case] header: &[u8],
    #[case] expected: Result<(u8, u64), NoCcmpHeader>,
) {
    let parsed = CcmpHeader::parse(header).map(|(header, _)| header);
    let expected = expected.map(|(id, pn)| CcmpHeader {
        key_id: KeyId::new(id).expect("ID"),
        pn: PacketNumber::new(pn).expect("48 bits"),
    });
    assert_eq!(parsed, expected);
}

#[test]
fn a_packet_number_has_48_bits() {
    assert_eq!(
        PacketNumber::new((1 << 48) - 1).map(PacketNumber::get),
        Some((1 << 48) - 1)
    );
    assert_eq!(PacketNumber::new(1 << 48), None);
}

#[test]
fn the_counter_block_is_flags_the_nonce_and_counter_1() {
    let nonce = Nonce {
        priority: Priority::of_qos_control(6),
        transmitter: MacAddress::new([0x02, 0x73, 0, 4, 0, 0x24]),
        pn: PacketNumber::new(0x0102_0304_0506).expect("48 bits"),
    };
    assert_eq!(
        counter_block(nonce),
        [1, 6, 0x02, 0x73, 0, 4, 0, 0x24, 1, 2, 3, 4, 5, 6, 0, 1]
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn any_bytes_are_no_ccmp_header_or_one_of_a_key_id_and_a_48_bit_pn_and_what_follows(
        bytes in prop::collection::vec(any::<u8>(), 0..32),
    ) {
        let Ok((header, rest)) = CcmpHeader::parse(&bytes) else {
            return Ok(());
        };
        prop_assert!(header.pn.get() < 1 << 48);
        prop_assert_eq!(rest, &bytes[CCMP_HEADER..]);
        let [pn0, pn1, _, key_id, pn2, pn3, pn4, pn5] =
            bytes[..CCMP_HEADER].try_into().expect("a header");
        prop_assert_eq!(KeyId::new(key_id >> KEY_ID_SHIFT), Some(header.key_id));
        prop_assert_eq!(
            header.pn.get(),
            u64::from_le_bytes([pn0, pn1, pn2, pn3, pn4, pn5, 0, 0])
        );
    }

    #[test]
    fn any_key_nonce_and_ciphertext_decrypt_to_as_many_bytes(
        key in any::<[u8; KEY_BYTES]>(),
        priority in any::<u8>(),
        transmitter in any::<[u8; 6]>(),
        pn in any::<[u8; PN_BYTES]>(),
        ciphertext in prop::collection::vec(any::<u8>(), 0..=MAX_PREFIX),
    ) {
        let nonce = Nonce {
            priority: Priority::of_qos_control(priority),
            transmitter: MacAddress::new(transmitter),
            pn: PacketNumber::of_header(pn),
        };
        let plaintext = decrypt(&TemporalKey(Box::new(key)), nonce, &ciphertext);
        prop_assert_eq!(plaintext.len(), ciphertext.len());
        // Counter mode: decrypting the plaintext gives the ciphertext back.
        prop_assert_eq!(decrypt(&TemporalKey(Box::new(key)), nonce, &plaintext), ciphertext);
    }
}

#[test]
fn a_key_is_32_hex_digits_and_never_shown() {
    let key = TemporalKey::from_hex("C97C1F67CE371185514A8A19F2BDD52F\n").expect("debugfs's text");
    assert_eq!(key, TemporalKey::from_hex(VECTOR_KEY).expect("a key"));
    assert_eq!(format!("{key:?}"), "TemporalKey(redacted)");
}

#[rstest]
#[case::short("c97c1f67")]
#[case::a_sign("+97c1f67ce371185514a8a19f2bdd52f")]
#[case::not_hex("g97c1f67ce371185514a8a19f2bdd52f")]
#[case::a_32_byte_key(&VECTOR_KEY.repeat(2))]
fn a_text_that_is_no_key_is_refused_without_showing_its_digits(#[case] text: &str) {
    let refused = TemporalKey::from_hex(text).expect_err("refused");
    assert!(!refused.to_string().contains("97c1"), "{refused}");
}

proptest! {
    /// No input makes hex panic, which we rely on (ADR-081). Random input is rarely decoded past
    /// its first pair of digits; text of hex digits and a few others gets further.
    #[test]
    fn any_text_is_a_key_or_refused(
        text: String,
        bytes: Vec<u8>,
        digits in "[0-9A-Fa-fg+]{30,34}\n?",
    ) {
        for text in [text, String::from_utf8_lossy(&bytes).into_owned(), digits] {
            #[expect(clippy::let_underscore_must_use, reason = "only that it returns is tested")]
            let _ = TemporalKey::from_hex(&text);
        }
    }
}

#[test]
fn a_key_is_wiped_as_it_is_dropped() {
    let mut key = TemporalKey::from_hex(VECTOR_KEY).expect("a key");
    key.wipe();
    assert_eq!(*key.0, [0; KEY_BYTES]);
}

#[test]
fn key_ids_end_at_3() {
    assert_eq!(KeyId::new(3), Some(KeyId(3)));
    assert_eq!(KeyId::new(4), None, "an IGTK's");
}

/// `tools/ccmp-reference` (nix/checks/rust-fixtures/fixtures.nix keeps it equal).
const REFERENCE: &str = include_str!("../../../../tests/fixtures/ccmp-v1.json");

#[derive(Debug, Deserialize)]
struct Reference {
    cases: Vec<ReferenceFrame>,
}

#[derive(Debug, Deserialize)]
struct ReferenceFrame {
    case: String,
    key: String,
    frame: String,
    plaintext: String,
}

#[test]
fn the_references_frames_decrypt_to_their_plaintexts_from_a_records_first_512_bytes() {
    let reference: Reference = serde_json::from_str(REFERENCE).expect("the reference's frames");
    assert_eq!(reference.cases.len(), 7);
    for ReferenceFrame {
        case,
        key,
        frame,
        plaintext,
    } in reference.cases
    {
        let frame = hex::decode(frame).expect("hex");
        let prefix = &frame[..frame.len().min(MAX_PREFIX)];
        let data = DataFrame::parse(prefix).expect(&case);
        let Body::Protected { ccmp, ciphertext } = data.body else {
            panic!("{case}: protected");
        };
        let nonce = Nonce {
            priority: data.priority,
            transmitter: data.transmitter,
            pn: ccmp.pn,
        };
        let key = TemporalKey::from_hex(&key).expect("a key");
        let decrypted = decrypt(&key, nonce, ciphertext);
        // A whole frame's last 8 bytes are its MIC.
        let plaintext = hex::decode(plaintext).expect("hex");
        let length = decrypted.len().min(plaintext.len());
        assert_eq!(decrypted[..length], plaintext[..length], "{case}");
        assert!(
            payload::parse(&decrypted, data.msdus, data.mesh).is_ok(),
            "{case}: its plaintext's check"
        );
    }
}
