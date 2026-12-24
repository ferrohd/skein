// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the rates and their TXTIME, against the independent reference's vectors and by hand.

use proptest::prelude::*;
use serde::Deserialize;

use super::*;

/// `tools/wifi-rates-reference --txtime` (nix/fixtures.nix keeps it equal).
const VECTORS: &str = include_str!("../../../../tests/fixtures/wifi-txtime-v1.json");

#[derive(Debug, Deserialize)]
struct Vectors {
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
struct Case {
    idx: i8,
    flags: u16,
    freq: u32,
    len: u64,
    duration: Option<u64>,
}

fn spectrum(freq: u32) -> Spectrum {
    Spectrum::of_mhz(freq).expect("a band's frequency")
}

#[test]
fn every_rate_of_the_reference_decodes_and_takes_its_txtime_and_none_other_does() {
    let vectors: Vectors = serde_json::from_str(VECTORS).expect("the vectors");
    assert!(vectors.cases.len() > 150, "{} cases", vectors.cases.len());
    for case in &vectors.cases {
        let spectrum = spectrum(case.freq);
        let got = Rate::decode(case.idx, case.flags, spectrum)
            .ok()
            .map(|rate| rate.txtime(case.len, spectrum).as_micros());
        assert_eq!(
            got,
            case.duration.map(u128::from),
            "index {} flags {:#x} on {} MHz, {} bytes",
            case.idx,
            case.flags,
            case.freq,
            case.len
        );
    }
}

#[test]
fn txtime_matches_the_durations_worked_out_by_hand() {
    // The reference's own (wifi-rates-reference, self_check): 1500 bytes unless noted.
    for (case, index, flags, spectrum, length, micros) in [
        // 20 + 4 ⌈12022 / 216⌉
        ("54 Mb/s", 7, 0, Spectrum::Ghz5, 1500, 244),
        // 20 + 4 ⌈134 / 24⌉
        ("an ACK at 6 Mb/s", 0, 0, Spectrum::Ghz5, 14, 44),
        // + 6 signal extension
        ("the same on 2.4 GHz", 4, 0, Spectrum::Ghz2_4, 14, 50),
        // 192 + 112
        ("1 Mb/s, long preamble", 0, 0, Spectrum::Ghz2_4, 14, 304),
        // 96 + ⌈12000 / 11⌉
        (
            "11 Mb/s, short preamble",
            3,
            SHORT_PREAMBLE,
            Spectrum::Ghz2_4,
            1500,
            1187,
        ),
        // 36 + 4 ⌈12022 / 260⌉
        ("HT20 MCS 7", 7, HT_MCS, Spectrum::Ghz5, 1500, 224),
        // 40 + 4 ⌈0.9 ⌈12022 / 1080⌉⌉ + 6
        (
            "HT40 MCS 15, short GI",
            15,
            HT_MCS | WIDTH_40 | SHORT_GI,
            Spectrum::Ghz2_4,
            1500,
            90,
        ),
        // 44 + 4 ⌈0.9 ⌈12054 / 1440⌉⌉
        (
            "VHT40 MCS 9 on two streams, short GI",
            0x19,
            VHT_MCS | WIDTH_40 | SHORT_GI,
            Spectrum::Ghz5,
            1500,
            80,
        ),
    ] {
        let rate = Rate::decode(index, flags, spectrum).expect(case);
        assert_eq!(
            rate.txtime(length, spectrum),
            Duration::from_micros(micros),
            "{case}"
        );
    }
}

fn dsss_at(rate: Dsss, preamble: Preamble) -> Rate {
    Rate::Dsss(DsssRate { rate, preamble })
}

fn ht(mcs: u8, streams: u8, width: HtWidth, guard: GuardInterval) -> Rate {
    let mcs = Mcs::new(mcs).expect("an HT MCS");
    let streams = Streams::new(streams).expect("HT streams");
    Rate::Ht(HtRate::new(mcs, streams, width, guard).expect("an HT rate"))
}

fn vht(mcs: u8, streams: u8, width: Width, guard: GuardInterval) -> Rate {
    let mcs = Mcs::new(mcs).expect("a VHT MCS");
    let streams = Streams::new(streams).expect("VHT streams");
    Rate::Vht(VhtRate::new(mcs, streams, width, guard).expect("a VHT rate"))
}

#[test]
fn a_rate_is_decoded_into_its_phy_streams_width_and_guard() {
    for (case, index, flags, spectrum, expected) in [
        (
            "2.4 GHz's first rates are DSSS; 1 Mb/s has no short preamble",
            0,
            SHORT_PREAMBLE,
            Spectrum::Ghz2_4,
            dsss_at(Dsss::Mbps1, Preamble::Long),
        ),
        (
            "5.5 Mb/s, short preamble",
            2,
            SHORT_PREAMBLE,
            Spectrum::Ghz2_4,
            dsss_at(Dsss::Mbps5_5, Preamble::Short),
        ),
        ("then OFDM", 4, 0, Spectrum::Ghz2_4, Rate::Ofdm(Ofdm::Mbps6)),
        (
            "5 GHz starts with OFDM",
            4,
            0,
            Spectrum::Ghz5,
            Rate::Ofdm(Ofdm::Mbps24),
        ),
        (
            "OFDM on 6 GHz",
            0,
            0,
            Spectrum::Ghz6,
            Rate::Ofdm(Ofdm::Mbps6),
        ),
        (
            "HT MCS 13: two streams of MCS 5",
            13,
            HT_MCS | WIDTH_40,
            Spectrum::Ghz2_4,
            ht(5, 2, HtWidth::Mhz40, GuardInterval::Long),
        ),
        (
            "VHT: streams less one in the high nibble",
            0x38,
            VHT_MCS | WIDTH_80 | SHORT_GI,
            Spectrum::Ghz5,
            vht(8, 4, Width::Mhz80, GuardInterval::Short),
        ),
        (
            "VHT: up to 8 streams",
            0x70,
            VHT_MCS | WIDTH_160,
            Spectrum::Ghz5,
            vht(0, 8, Width::Mhz160, GuardInterval::Long),
        ),
    ] {
        assert_eq!(Rate::decode(index, flags, spectrum), Ok(expected), "{case}");
    }
    for (case, index, flags, spectrum) in [
        ("no rate", -1, 0, Spectrum::Ghz2_4),
        ("past 2.4 GHz's twelve", 12, 0, Spectrum::Ghz2_4),
        ("past 5 GHz's eight", 8, 0, Spectrum::Ghz5),
        ("HT MCS 32", 32, HT_MCS, Spectrum::Ghz5),
        ("VHT MCS 10", 0x0a, VHT_MCS, Spectrum::Ghz5),
        ("VHT20 MCS 9 on one stream", 9, VHT_MCS, Spectrum::Ghz5),
        ("HT at 80 MHz", 7, HT_MCS | WIDTH_80, Spectrum::Ghz5),
        ("HT at 160 MHz", 7, HT_MCS | WIDTH_160, Spectrum::Ghz5),
        ("VHT on 2.4 GHz", 0x08, VHT_MCS | WIDTH_40, Spectrum::Ghz2_4),
        ("HT on 6 GHz", 7, HT_MCS | WIDTH_40, Spectrum::Ghz6),
        ("VHT on 6 GHz", 0x08, VHT_MCS | WIDTH_40, Spectrum::Ghz6),
    ] {
        assert_eq!(
            Rate::decode(index, flags, spectrum),
            Err(UnknownRate {
                index,
                flags,
                spectrum
            }),
            "{case}"
        );
    }
}

fn basic(mbps: &[u64]) -> BasicRates {
    BasicRates::of_mbps(mbps.iter().copied()).expect("basic rates")
}

#[test]
fn the_ack_goes_at_the_highest_basic_rate_at_or_below_the_frames_in_its_class() {
    // Skein's basic rates, 6, 12 and 24 Mb/s (04 §4.1).
    let skein = basic(&[6, 12, 24]);
    let ofdm = |index| Rate::decode(index, 0, Spectrum::Ghz5).expect("OFDM");
    let ht = |index| Rate::decode(index, HT_MCS | WIDTH_40, Spectrum::Ghz5).expect("HT");
    let vht = |index| Rate::decode(index, VHT_MCS | WIDTH_40, Spectrum::Ghz5).expect("VHT");
    let dsss = |index| Rate::decode(index, SHORT_PREAMBLE, Spectrum::Ghz2_4).expect("DSSS");
    for (case, frame, basic, ack) in [
        ("6 Mb/s", ofdm(0), &skein, Rate::Ofdm(Ofdm::Mbps6)),
        ("9 Mb/s: 6", ofdm(1), &skein, Rate::Ofdm(Ofdm::Mbps6)),
        ("18 Mb/s: 12", ofdm(3), &skein, Rate::Ofdm(Ofdm::Mbps12)),
        ("54 Mb/s: 24", ofdm(7), &skein, Rate::Ofdm(Ofdm::Mbps24)),
        (
            "HT MCS 0, reference 6",
            ht(0),
            &skein,
            Rate::Ofdm(Ofdm::Mbps6),
        ),
        (
            "HT MCS 2, reference 18",
            ht(2),
            &skein,
            Rate::Ofdm(Ofdm::Mbps12),
        ),
        (
            "HT MCS 15, reference 54",
            ht(15),
            &skein,
            Rate::Ofdm(Ofdm::Mbps24),
        ),
        (
            "VHT MCS 9, reference 54",
            vht(0x19),
            &skein,
            Rate::Ofdm(Ofdm::Mbps24),
        ),
        (
            "no basic rate at or below: the mandatory 12",
            ofdm(3),
            &basic(&[24, 36]),
            Rate::Ofdm(Ofdm::Mbps12),
        ),
        (
            "every DSSS rate is mandatory: the frame's own, with its preamble",
            dsss(3),
            &skein,
            dsss_at(Dsss::Mbps11, Preamble::Short),
        ),
        (
            "a basic DSSS rate at or below",
            dsss(3),
            &basic(&[1, 2, 6]),
            dsss_at(Dsss::Mbps2, Preamble::Short),
        ),
        (
            "1 Mb/s, whose preamble is the long one alone",
            dsss(3),
            &basic(&[1, 6]),
            dsss_at(Dsss::Mbps1, Preamble::Long),
        ),
    ] {
        assert_eq!(frame.response(basic), ack, "{case}");
    }
}

#[test]
fn sifs_and_the_band_follow_the_frequency() {
    assert_eq!(sifs(Spectrum::Ghz2_4), Duration::from_micros(10));
    assert_eq!(sifs(Spectrum::Ghz5), Duration::from_micros(16));
    assert_eq!(sifs(Spectrum::Ghz6), Duration::from_micros(16));
    for (mhz, band) in [
        (2412, Some(Spectrum::Ghz2_4)),
        (2484, Some(Spectrum::Ghz2_4)),
        (5180, Some(Spectrum::Ghz5)),
        (5885, Some(Spectrum::Ghz5)),
        (6415, Some(Spectrum::Ghz6)),
        (3000, None),
    ] {
        assert_eq!(Spectrum::of_mhz(mhz), band, "{mhz} MHz");
    }
}

#[test]
fn a_basic_rate_must_be_a_legacy_rate() {
    assert_eq!(BasicRates::of_mbps([6, 7]), Err(UnknownBasicRate(7)));
    assert_eq!(
        basic(&[1, 11, 54]),
        BasicRates {
            dsss: vec![Dsss::Mbps1, Dsss::Mbps11],
            ofdm: vec![Ofdm::Mbps54],
        }
    );
}

#[test]
fn streams_and_mcss_end_where_802_11_ends_them_and_the_ltfs_are_its_tables() {
    assert_eq!(Streams::<HT_STREAMS>::new(0), None, "no stream");
    assert_eq!(Streams::<HT_STREAMS>::new(5), None, "HT has 4");
    assert_eq!(Streams::<VHT_STREAMS>::new(9), None, "VHT has 8");
    assert_eq!(HtMcs::new(8), None, "an HT stream's MCSs end at 7");
    assert_eq!(VhtMcs::new(10), None, "VHT's at 9");
    // Table 19-13 and Table 21-13.
    let ht: Vec<u64> = (1..=HT_STREAMS)
        .map(|n| Streams::<HT_STREAMS>::new(n).expect("streams").ltfs())
        .collect();
    assert_eq!(ht, [1, 2, 4, 4]);
    let vht: Vec<u64> = (1..=VHT_STREAMS)
        .map(|n| Streams::<VHT_STREAMS>::new(n).expect("streams").ltfs())
        .collect();
    assert_eq!(vht, [1, 2, 4, 4, 6, 6, 8, 8]);
}

fn spectra() -> impl Strategy<Value = Spectrum> {
    prop::sample::select(vec![Spectrum::Ghz2_4, Spectrum::Ghz5, Spectrum::Ghz6])
}

/// Any basic rates, of 802.11's legacy ones.
fn basic_rates() -> impl Strategy<Value = BasicRates> {
    let mbps = prop::sample::select(vec![1, 2, 11, 6, 9, 12, 18, 24, 36, 48, 54]);
    prop::collection::vec(mbps, 0..6).prop_map(|mbps| basic(&mbps))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn any_index_and_flags_are_refused_or_a_rate_of_the_band_whose_txtime_grows_with_the_length(
        index in any::<i8>(),
        flags in any::<u16>(),
        spectrum in spectra(),
        length in any::<u64>(),
        basic in basic_rates(),
    ) {
        let Ok(rate) = Rate::decode(index, flags, spectrum) else {
            return Ok(());
        };
        match rate {
            Rate::Dsss(_) => prop_assert_eq!(spectrum, Spectrum::Ghz2_4),
            Rate::Ht(_) => prop_assert_ne!(spectrum, Spectrum::Ghz6),
            Rate::Vht(_) => prop_assert_eq!(spectrum, Spectrum::Ghz5),
            Rate::Ofdm(_) => {}
        }
        let txtime = rate.txtime(length, spectrum);
        prop_assert!(txtime >= rate.txtime(length.saturating_sub(1), spectrum));
        prop_assert!(txtime >= Duration::from_micros(LEGACY_PREAMBLE_US));
        let ack = rate.response(&basic);
        prop_assert!(matches!(ack, Rate::Dsss(_) | Rate::Ofdm(_)), "{ack:?}");
        prop_assert!(ack.txtime(ACK_LENGTH, spectrum) > Duration::ZERO);
    }
}
