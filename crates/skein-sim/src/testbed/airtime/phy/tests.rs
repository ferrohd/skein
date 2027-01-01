// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the rates and their TXTIME, against the independent reference's vectors and by hand.

use proptest::prelude::*;
use rstest::rstest;
use serde::Deserialize;

use super::*;
use crate::testbed::airtime::units::Octets;

/// `tools/wifi-rates-reference --txtime` (nix/checks/rust-fixtures/fixtures.nix keeps it equal).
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
            .map(|rate| rate.txtime(Octets::new(case.len)).as_micros());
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

// The reference's own (wifi-rates-reference, self_check): 1500 bytes unless noted.
#[rstest]
// 20 + 4 ⌈12022 / 216⌉
#[case::at_54_mbps(7, 0, Spectrum::Ghz5, 1500, 244)]
// 20 + 4 ⌈134 / 24⌉
#[case::an_ack_at_6_mbps(0, 0, Spectrum::Ghz5, 14, 44)]
// + 6 signal extension
#[case::the_same_on_2_4_ghz(4, 0, Spectrum::Ghz2_4, 14, 50)]
// 192 + 112
#[case::at_1_mbps_long_preamble(0, 0, Spectrum::Ghz2_4, 14, 304)]
// 96 + ⌈12000 / 11⌉
#[case::at_11_mbps_short_preamble(3, SHORT_PREAMBLE, Spectrum::Ghz2_4, 1500, 1187)]
// 36 + 4 ⌈12022 / 260⌉
#[case::ht20_mcs_7(7, HT_MCS, Spectrum::Ghz5, 1500, 224)]
// 40 + 4 ⌈0.9 ⌈12022 / 1080⌉⌉ + 6
#[case::ht40_mcs_15_short_gi(15, HT_MCS | WIDTH_40 | SHORT_GI, Spectrum::Ghz2_4, 1500, 90)]
// 44 + 4 ⌈0.9 ⌈12054 / 1440⌉⌉
#[case::vht40_mcs_9_on_two_streams_short_gi(
    0x19,
    VHT_MCS | WIDTH_40 | SHORT_GI,
    Spectrum::Ghz5,
    1500,
    80
)]
fn txtime_matches_the_durations_worked_out_by_hand(
    #[case] index: i8,
    #[case] flags: u16,
    #[case] spectrum: Spectrum,
    #[case] length: u64,
    #[case] micros: u64,
) {
    let rate = Rate::decode(index, flags, spectrum).expect("a rate");
    assert_eq!(
        rate.txtime(Octets::new(length)),
        Duration::from_micros(micros)
    );
}

fn dsss_at(rate: Dsss, preamble: Preamble) -> Phy {
    Phy::Dsss(DsssRate { rate, preamble })
}

fn ht(mcs: u8, streams: u8, width: HtWidth, guard: GuardInterval) -> Phy {
    let mcs = Mcs::new(mcs).expect("an HT MCS");
    let streams = Streams::new(streams).expect("HT streams");
    Phy::Ht(HtRate::new(mcs, streams, width, guard).expect("an HT rate"))
}

fn vht(mcs: u8, streams: u8, width: Width, guard: GuardInterval) -> Phy {
    let mcs = Mcs::new(mcs).expect("a VHT MCS");
    let streams = Streams::new(streams).expect("VHT streams");
    Phy::Vht(VhtRate::new(mcs, streams, width, guard).expect("a VHT rate"))
}

#[rstest]
#[case::on_2_4_ghz_the_first_rates_are_dsss_and_1_mbps_has_no_short_preamble(
    0,
    SHORT_PREAMBLE,
    Spectrum::Ghz2_4,
    dsss_at(Dsss::Mbps1, Preamble::Long)
)]
#[case::at_5_5_mbps_short_preamble(
    2,
    SHORT_PREAMBLE,
    Spectrum::Ghz2_4,
    dsss_at(Dsss::Mbps5_5, Preamble::Short)
)]
#[case::then_ofdm(4, 0, Spectrum::Ghz2_4, Phy::Ofdm(Ofdm::Mbps6))]
#[case::on_5_ghz_the_first_is_ofdm(4, 0, Spectrum::Ghz5, Phy::Ofdm(Ofdm::Mbps24))]
#[case::ofdm_on_6_ghz(0, 0, Spectrum::Ghz6, Phy::Ofdm(Ofdm::Mbps6))]
#[case::ht_mcs_13_is_two_streams_of_mcs_5(
    13,
    HT_MCS | WIDTH_40,
    Spectrum::Ghz2_4,
    ht(5, 2, HtWidth::Mhz40, GuardInterval::Long)
)]
#[case::vht_streams_less_one_in_the_high_nibble(
    0x38,
    VHT_MCS | WIDTH_80 | SHORT_GI,
    Spectrum::Ghz5,
    vht(8, 4, Width::Mhz80, GuardInterval::Short)
)]
#[case::vht_up_to_8_streams(
    0x70,
    VHT_MCS | WIDTH_160,
    Spectrum::Ghz5,
    vht(0, 8, Width::Mhz160, GuardInterval::Long)
)]
fn a_rate_is_decoded_into_its_phy_streams_width_and_guard_on_its_band(
    #[case] index: i8,
    #[case] flags: u16,
    #[case] spectrum: Spectrum,
    #[case] phy: Phy,
) {
    assert_eq!(
        Rate::decode(index, flags, spectrum),
        Ok(Rate { phy, spectrum })
    );
}

#[rstest]
#[case::no_rate(-1, 0, Spectrum::Ghz2_4)]
#[case::past_the_twelve_of_2_4_ghz(12, 0, Spectrum::Ghz2_4)]
#[case::past_the_eight_of_5_ghz(8, 0, Spectrum::Ghz5)]
#[case::ht_mcs_32(32, HT_MCS, Spectrum::Ghz5)]
#[case::vht_mcs_10(0x0a, VHT_MCS, Spectrum::Ghz5)]
#[case::vht20_mcs_9_on_one_stream(9, VHT_MCS, Spectrum::Ghz5)]
#[case::ht_at_80_mhz(7, HT_MCS | WIDTH_80, Spectrum::Ghz5)]
#[case::ht_at_160_mhz(7, HT_MCS | WIDTH_160, Spectrum::Ghz5)]
#[case::vht_on_2_4_ghz(0x08, VHT_MCS | WIDTH_40, Spectrum::Ghz2_4)]
#[case::ht_on_6_ghz(7, HT_MCS | WIDTH_40, Spectrum::Ghz6)]
#[case::vht_on_6_ghz(0x08, VHT_MCS | WIDTH_40, Spectrum::Ghz6)]
fn an_index_and_flags_of_no_rate_on_the_band_are_refused(
    #[case] index: i8,
    #[case] flags: u16,
    #[case] spectrum: Spectrum,
) {
    assert_eq!(
        Rate::decode(index, flags, spectrum),
        Err(UnknownRate {
            index,
            flags,
            spectrum
        })
    );
}

fn basic(mbps: &[u64]) -> BasicRates {
    BasicRates::of_mbps(mbps.iter().copied()).expect("basic rates")
}

/// Skein's basic rates, 6, 12 and 24 Mb/s (04 §4.1).
fn skein() -> BasicRates {
    basic(&[6, 12, 24])
}

/// 5 GHz's OFDM rate `index`.
fn ofdm(index: i8) -> Rate {
    Rate::decode(index, 0, Spectrum::Ghz5).expect("OFDM")
}

/// 5 GHz's HT40 rate `index`.
fn ht40(index: i8) -> Rate {
    Rate::decode(index, HT_MCS | WIDTH_40, Spectrum::Ghz5).expect("HT")
}

/// 5 GHz's VHT40 rate `index`.
fn vht40(index: i8) -> Rate {
    Rate::decode(index, VHT_MCS | WIDTH_40, Spectrum::Ghz5).expect("VHT")
}

/// 2.4 GHz's DSSS rate `index`, with a short preamble.
fn dsss(index: i8) -> Rate {
    Rate::decode(index, SHORT_PREAMBLE, Spectrum::Ghz2_4).expect("DSSS")
}

#[rstest]
#[case::at_6_mbps(ofdm(0), skein(), Phy::Ofdm(Ofdm::Mbps6))]
#[case::at_9_mbps_6(ofdm(1), skein(), Phy::Ofdm(Ofdm::Mbps6))]
#[case::at_18_mbps_12(ofdm(3), skein(), Phy::Ofdm(Ofdm::Mbps12))]
#[case::at_54_mbps_24(ofdm(7), skein(), Phy::Ofdm(Ofdm::Mbps24))]
#[case::ht_mcs_0_reference_6(ht40(0), skein(), Phy::Ofdm(Ofdm::Mbps6))]
#[case::ht_mcs_2_reference_18(ht40(2), skein(), Phy::Ofdm(Ofdm::Mbps12))]
#[case::ht_mcs_15_reference_54(ht40(15), skein(), Phy::Ofdm(Ofdm::Mbps24))]
#[case::vht_mcs_9_reference_54(vht40(0x19), skein(), Phy::Ofdm(Ofdm::Mbps24))]
#[case::no_basic_rate_at_or_below_the_mandatory_12(
    ofdm(3),
    basic(&[24, 36]),
    Phy::Ofdm(Ofdm::Mbps12)
)]
#[case::every_dsss_rate_is_mandatory_the_frames_own_with_its_preamble(
    dsss(3),
    skein(),
    dsss_at(Dsss::Mbps11, Preamble::Short)
)]
#[case::a_basic_dsss_rate_at_or_below(
    dsss(3),
    basic(&[1, 2, 6]),
    dsss_at(Dsss::Mbps2, Preamble::Short)
)]
#[case::at_1_mbps_whose_preamble_is_the_long_one_alone(
    dsss(3),
    basic(&[1, 6]),
    dsss_at(Dsss::Mbps1, Preamble::Long)
)]
fn the_ack_goes_at_the_highest_basic_rate_at_or_below_the_frames_in_its_class_on_its_band(
    #[case] frame: Rate,
    #[case] basic: BasicRates,
    #[case] ack: Phy,
) {
    assert_eq!(
        frame.response(&basic),
        Rate {
            phy: ack,
            spectrum: frame.spectrum
        }
    );
}

#[rstest]
#[case::erps_on_2_4_ghz(Spectrum::Ghz2_4, 10)]
#[case::ofdms_on_5_ghz(Spectrum::Ghz5, 16)]
#[case::ofdms_on_6_ghz(Spectrum::Ghz6, 16)]
fn sifs_is_erps_on_2_4_ghz_and_ofdms_on_5_and_6_ghz(
    #[case] spectrum: Spectrum,
    #[case] micros: u64,
) {
    assert_eq!(sifs(spectrum), Duration::from_micros(micros));
}

// Each frequency's channel (ch) and its source: hwsim's tables, mac80211_hwsim_main.c's
// `hwsim_channels_*`, by their first and last; Linux's numbering, net/wireless/util.c's
// `ieee80211_freq_khz_to_channel` and `ieee80211_channel_to_freq_khz`.
#[rstest]
#[case::the_first_of_s1g_ch_1_hwsim(902, None)]
#[case::below_the_first_of_2_4_ghz_ch_1_hwsim(2411, None)]
#[case::the_first_of_2_4_ghz_ch_1_hwsim(2412, Some(Spectrum::Ghz2_4))]
#[case::the_last_of_2_4_ghz_ch_14_hwsim(2484, Some(Spectrum::Ghz2_4))]
#[case::past_the_last_of_2_4_ghz_ch_14_hwsim(2485, None)]
#[case::wmediumds_2_4_ghz_edge_rates_c(3000, None)]
#[case::below_ch_182_of_4_9_ghz_linux(4909, None)]
#[case::ch_182_of_4_9_ghz_linux(4910, Some(Spectrum::Ghz5))]
#[case::ch_196_of_4_9_ghz_linux(4980, Some(Spectrum::Ghz5))]
#[case::past_ch_196_of_4_9_ghz_linux(4981, None)]
#[case::below_the_first_of_5_ghz_ch_36_hwsim(5179, None)]
#[case::the_first_of_5_ghz_ch_36_hwsim(5180, Some(Spectrum::Ghz5))]
#[case::ch_177_of_5_ghz_hwsim(5885, Some(Spectrum::Ghz5))]
#[case::ch_180_of_5_ghz_hwsim(5900, Some(Spectrum::Ghz5))]
#[case::between_ch_180_and_181_hwsim(5901, Some(Spectrum::Ghz5))]
#[case::ch_181_of_5_ghz_hwsim(5905, Some(Spectrum::Ghz5))]
#[case::below_the_last_of_5_ghz_ch_185_hwsim(5924, Some(Spectrum::Ghz5))]
#[case::the_last_of_5_ghz_ch_185_hwsim(5925, Some(Spectrum::Ghz5))]
#[case::past_the_last_of_5_ghz_ch_185_hwsim(5926, None)]
#[case::below_ch_2_of_6_ghz_linux(5934, None)]
#[case::ch_2_of_6_ghz_linux(5935, Some(Spectrum::Ghz6))]
#[case::past_ch_2_of_6_ghz_linux(5936, None)]
#[case::below_the_first_of_6_ghz_ch_1_hwsim(5954, None)]
#[case::the_first_of_6_ghz_ch_1_hwsim(5955, Some(Spectrum::Ghz6))]
#[case::ch_93_of_6_ghz_hwsim(6415, Some(Spectrum::Ghz6))]
#[case::the_last_of_6_ghz_ch_233_hwsim(7115, Some(Spectrum::Ghz6))]
#[case::past_the_last_of_6_ghz_ch_233_hwsim(7116, None)]
#[case::the_top_of_ch_233_of_6_ghz_hwsim(7125, None)]
#[case::ch_1_of_60_ghz_linux(58320, None)]
fn a_frequency_is_on_the_band_of_the_channel_table_that_has_it(
    #[case] mhz: u32,
    #[case] band: Option<Spectrum>,
) {
    assert_eq!(Spectrum::of_mhz(mhz), band);
}

/// wmediumd's 2.4 GHz ends below it, and so does the reference's: `band_2ghz` (`rates.c`, patch
/// 0003) and `two_ghz` (`tools/wifi-rates-reference`), the only band either tells apart.
const WMEDIUMD_ABOVE_2_4_GHZ_MHZ: u32 = 3000;

#[test]
fn every_band_is_on_the_side_of_3000_mhz_wmediumd_puts_it() {
    for mhz in 0..=10_000 {
        let Some(spectrum) = Spectrum::of_mhz(mhz) else {
            continue;
        };
        let agrees = match spectrum {
            Spectrum::Ghz2_4 => mhz < WMEDIUMD_ABOVE_2_4_GHZ_MHZ,
            Spectrum::Ghz5 | Spectrum::Ghz6 => mhz >= WMEDIUMD_ABOVE_2_4_GHZ_MHZ,
        };
        assert!(
            agrees,
            "{mhz} MHz is {spectrum:?}, but wmediumd and the reference put it on the other band"
        );
    }
}

#[test]
fn the_legacy_rates_are_declared_in_the_order_of_hwsims_rate_table() {
    // `hwsim_rates` (`mac80211_hwsim_main.c`, linux 7.3.9), each `.bitrate` in 100 kb/s: the four
    // DSSS rates, then the eight OFDM ones.
    let (dsss, ofdm) = [10, 20, 55, 110, 60, 90, 120, 180, 240, 360, 480, 540].split_at(4);
    let declared: Vec<u64> = Dsss::VARIANTS
        .iter()
        .map(|rate| rate.hundreds_of_kbps())
        .collect();
    assert_eq!(declared, dsss);
    let tabled: Vec<Option<Ofdm>> = ofdm.iter().map(|&b| Ofdm::of_mbps(b / 10)).collect();
    assert_eq!(
        tabled,
        Ofdm::VARIANTS.iter().copied().map(Some).collect::<Vec<_>>()
    );
}

#[test]
fn a_basic_rate_must_be_a_legacy_rate_and_each_counts_once_whatever_its_place() {
    assert_eq!(BasicRates::of_mbps([6, 7]), Err(UnknownBasicRate(7)));
    assert_eq!(
        basic(&[11, 54, 1, 11]),
        BasicRates {
            dsss: BTreeSet::from([Dsss::Mbps1, Dsss::Mbps11]),
            ofdm: BTreeSet::from([Ofdm::Mbps54]),
        }
    );
}

// 19.5's per-stream table and 21.5's: N_BPSCS and R; Table 10-10: the non-HT reference rate.
#[rstest]
#[case::bpsk_1_2(0, 1, (1, 2), Ofdm::Mbps6)]
#[case::qpsk_1_2(1, 2, (1, 2), Ofdm::Mbps12)]
#[case::qpsk_3_4(2, 2, (3, 4), Ofdm::Mbps18)]
#[case::qam16_1_2(3, 4, (1, 2), Ofdm::Mbps24)]
#[case::qam16_3_4(4, 4, (3, 4), Ofdm::Mbps36)]
#[case::qam64_2_3(5, 6, (2, 3), Ofdm::Mbps48)]
#[case::qam64_3_4(6, 6, (3, 4), Ofdm::Mbps54)]
#[case::qam64_5_6_has_no_reference_of_its_own(7, 6, (5, 6), Ofdm::Mbps54)]
#[case::qam256_3_4_vhts_alone(8, 8, (3, 4), Ofdm::Mbps54)]
#[case::qam256_5_6_vhts_alone(9, 8, (5, 6), Ofdm::Mbps54)]
fn each_vht_mcs_index_is_its_row_of_802_11s_tables_and_an_ht_one_up_to_7(
    #[case] index: u8,
    #[case] bits: u64,
    #[case] rate: (u64, u64),
    #[case] reference: Ofdm,
) {
    let row = McsRow {
        index,
        bits,
        rate,
        reference,
    };
    assert_eq!(VhtMcs::new(index).map(Mcs::row), Some(row));
    let ht = HtMcs::new(index).map(Mcs::row);
    assert_eq!(ht, (index <= HT_HIGHEST_MCS).then_some(row));
}

#[test]
fn each_mcs_index_is_one_schemes_declared_in_the_order_of_the_index() {
    let indexes: Vec<u8> = Scheme::VARIANTS
        .iter()
        .map(|scheme| scheme.row().index)
        .collect();
    assert_eq!(indexes, (0..=VHT_HIGHEST_MCS).collect::<Vec<_>>());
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

#[rstest]
#[case::dsss_with_its_short_preamble(
    2,
    SHORT_PREAMBLE,
    Spectrum::Ghz2_4,
    "5.5 Mb/s DSSS, short preamble"
)]
#[case::one_mbps_with_the_long_one_alone(
    0,
    SHORT_PREAMBLE,
    Spectrum::Ghz2_4,
    "1 Mb/s DSSS, long preamble"
)]
#[case::ofdm(4, 0, Spectrum::Ghz5, "24 Mb/s OFDM")]
#[case::ht_by_its_index(15, HT_MCS | WIDTH_40 | SHORT_GI, Spectrum::Ghz5, "HT40 MCS 15, short GI")]
#[case::vht_by_its_mcs_and_streams(0x19, VHT_MCS | WIDTH_80, Spectrum::Ghz5, "VHT80 MCS 9 NSS 2, long GI")]
fn a_rate_is_named_as_802_11_names_it(
    #[case] index: i8,
    #[case] flags: u16,
    #[case] spectrum: Spectrum,
    #[case] name: &str,
) {
    let rate = Rate::decode(index, flags, spectrum).expect("a rate");
    assert_eq!(rate.to_string(), name);
}

#[test]
fn a_rate_of_no_band_is_named_by_its_index_flags_and_band() {
    let refused = Rate::decode(8, 0, Spectrum::Ghz5).expect_err("past 5 GHz's rates");
    assert_eq!(refused.to_string(), "rate index 8 with flags 0x0 on 5 GHz");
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
        prop_assert_eq!(rate.spectrum(), spectrum);
        match rate.phy {
            Phy::Dsss(_) => prop_assert_eq!(spectrum, Spectrum::Ghz2_4),
            Phy::Ht(_) => prop_assert_ne!(spectrum, Spectrum::Ghz6),
            Phy::Vht(_) => prop_assert_eq!(spectrum, Spectrum::Ghz5),
            Phy::Ofdm(_) => {}
        }
        let txtime = rate.txtime(Octets::new(length));
        prop_assert!(txtime >= rate.txtime(Octets::new(length.saturating_sub(1))));
        prop_assert!(txtime >= Duration::from_micros(LEGACY_PREAMBLE_US));
        let ack = rate.response(&basic);
        prop_assert_eq!(ack.spectrum(), spectrum);
        prop_assert!(matches!(ack.phy, Phy::Dsss(_) | Phy::Ofdm(_)), "{ack:?}");
        prop_assert!(ack.txtime(ACK_LENGTH) > Duration::ZERO);
    }
}
