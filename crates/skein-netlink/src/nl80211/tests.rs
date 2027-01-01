// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of nl80211's replies: the kernel's own, recorded, and made-up ones for what it does not
//! send every run.

use netlink_packet_core::{DefaultNla, Emitable as _, Nla as _, ParseableParametrized as _};
use netlink_packet_generic::GenlHeader;
use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::{assert_text_forms, if_index};
use strum::VariantArray;

use super::*;
use crate::testing::{changed, logged, recorded_bytes};

fn reply(attributes: Vec<Nl80211Attr>) -> Nl80211Message {
    Nl80211Message::new(Nl80211Command::NewInterface, attributes)
}

#[test]
fn only_interfaces_named_for_a_band_count_with_their_channels() {
    let replies = [
        reply(vec![
            Nl80211Attr::IfIndex(5),
            Nl80211Attr::IfName("mesh5".to_owned()),
            Nl80211Attr::WiphyFreq(5660),
            Nl80211Attr::ChannelWidth(Nl80211ChannelWidth::Mhz(40)),
            Nl80211Attr::CenterFreq1(5670),
        ]),
        // Down: no channel.
        reply(vec![
            Nl80211Attr::IfIndex(4),
            Nl80211Attr::IfName("mesh24".to_owned()),
        ]),
        reply(vec![
            Nl80211Attr::IfIndex(9),
            Nl80211Attr::IfName("wlan0".to_owned()),
        ]),
        reply(vec![Nl80211Attr::IfName("mesh24".to_owned())]),
    ];
    assert_eq!(
        interfaces(&replies),
        [
            Interface::new(
                Band::Mesh5,
                if_index(5),
                Some(Channel {
                    frequency: Khz::from_mhz(5660),
                    width: Some(Width::Mhz40),
                    center1: Some(Khz::from_mhz(5670)),
                })
            ),
            Interface::new(Band::Mesh24, if_index(4), None),
        ]
    );
}

/// The interfaces of a `mesh5` reply at index 5 on `frequency` with its centre on `center1`, MHz,
/// and what reading them logs.
fn on(frequency: u32, center1: u32) -> (Vec<Interface>, String) {
    let replies = [reply(vec![
        Nl80211Attr::IfIndex(5),
        Nl80211Attr::IfName("mesh5".to_owned()),
        Nl80211Attr::WiphyFreq(frequency),
        Nl80211Attr::CenterFreq1(center1),
    ])];
    let mut read = Vec::new();
    let log = logged(|| read = interfaces(&replies));
    (read, log)
}

/// The interface [`on`] reads, at index 5 on `mesh5`: on `frequency`, with its centre on
/// `center1` if any.
fn mesh5_on(frequency: Khz, center1: Option<Khz>) -> Interface {
    Interface::new(
        Band::Mesh5,
        if_index(5),
        Some(Channel {
            frequency,
            width: None,
            center1,
        }),
    )
}

#[test]
fn a_frequency_up_to_what_a_u32_of_khz_holds_is_read_quietly() {
    // u32::MAX kHz is 4_294_967.295 MHz.
    let highest = Khz::from_mhz(4_294_967);
    assert_eq!(
        on(4_294_967, 4_294_967),
        (vec![mesh5_on(highest, Some(highest))], String::new())
    );
}

#[test]
fn a_centre_a_u32_of_khz_does_not_hold_is_left_out_as_an_unknown_width_is() {
    assert_eq!(
        on(5660, 4_294_968),
        (vec![mesh5_on(Khz::from_mhz(5660), None)], String::new())
    );
}

#[rstest]
#[case::a_mhz_past_it(4_294_968, 5670)]
#[case::the_largest_u32_with_its_centre_there(u32::MAX, u32::MAX)]
fn an_interface_on_a_frequency_a_u32_of_khz_does_not_hold_is_left_out_and_logged(
    #[case] frequency: u32,
    #[case] center1: u32,
) {
    let (read, log) = on(frequency, center1);
    assert_eq!(read, []);
    assert!(
        log.contains(&format!(
            "an interface on a frequency beyond u32 kHz is left out \
             interface=mesh5 index=5 mhz={frequency}"
        )),
        "{log}"
    );
}

/// The width of a `mesh24` on 2412 MHz whose reply holds `width`, if any.
fn width_of(width: Option<Nl80211ChannelWidth>) -> Option<Width> {
    let mut attributes = vec![
        Nl80211Attr::IfIndex(4),
        Nl80211Attr::IfName("mesh24".to_owned()),
        Nl80211Attr::WiphyFreq(2412),
    ];
    attributes.extend(width.map(Nl80211Attr::ChannelWidth));
    let [interface] = interfaces(&[reply(attributes)])[..] else {
        panic!("one interface");
    };
    interface.channel().expect("on a channel").width
}

#[test]
fn each_of_nl80211s_widths_is_read_into_its_own() {
    // `enum nl80211_chan_width`'s numbers, in `Width`'s order.
    for (number, &width) in (0_u32..).zip(Width::VARIANTS) {
        let given = Nl80211ChannelWidth::from(number);
        assert_eq!(width_of(Some(given)), Some(width), "{number}: {given:?}");
    }
}

#[rstest]
#[case::left_out(None)]
#[case::a_number_nl80211_does_not_have_yet(Some(Nl80211ChannelWidth::Other(14)))]
#[case::mhz_nl80211_has_no_width_of(Some(Nl80211ChannelWidth::Mhz(60)))]
fn a_width_the_kernel_left_out_or_this_code_does_not_know_is_none(
    #[case] width: Option<Nl80211ChannelWidth>,
) {
    assert_eq!(width_of(width), None);
}

/// Node 1's station dump of its `mesh24` in the VM test `sim-events` (2026-12-22, kernel 7.3.9,
/// captured with nlmon in its namespace at about t = 139 s): node 4, with every attribute mac80211
/// puts for a mesh peer, `NL80211_STA_INFO_AIRTIME_LINK_METRIC` among them (`08002900 b7000000`, a
/// u32), and per-TID statistics.
const STATION: &str = concat!(
    "13010000 08000300 03000000 0c009900 01000000 00000000 0a000600 02730004 00240000 08002e00 01000000 ",
    "7c091580 08001000 7f000000 08000100 5b000000 0c002a00 8371fa87 04000000 08000200 4e170400 08000300 ",
    "9cdf0100 0c001700 4e170400 00000000 0c001800 9cdf0100 00000000 0c002000 00000000 00000000 0c002700 ",
    "00000000 00000000 05000700 bc000000 05000d00 bc000000 24000800 08000500 b0040000 06000100 b0040000 ",
    "04000300 05000200 05000000 04000400 14000e00 08000500 68010000 06000100 68010000 08000900 33080000 ",
    "08000a00 fe010000 08000b00 3f040000 08000c00 45000000 08001b00 0caf0000 06000400 00000000 06000500 ",
    "00000000 05000600 04000000 08002900 b7000000 08001400 01000000 08001500 01000000 08001600 01000000 ",
    "05002600 00000000 05002b00 00000000 14000f80 05000400 02000000 06000500 c8000000 0c001100 fe000000 ",
    "ba000000 0c001c00 00000000 00000000 38081f80 80000180 0c000100 08030000 00000000 0c000200 f7010000 ",
    "00000000 0c000300 3f040000 00000000 0c000400 45000000 00000000 4c000600 08000100 00000000 08000200 ",
    "00000000 08000300 f7010000 08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 ",
    "08000900 0edc0100 08000a00 f7010000 80000280 0c000100 00000000 00000000 0c000200 00000000 00000000 ",
    "0c000300 00000000 00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 ",
    "08000300 00000000 08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 ",
    "00000000 08000a00 00000000 80000380 0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 ",
    "00000000 00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 08000300 ",
    "00000000 08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 00000000 ",
    "08000a00 00000000 80000480 0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 00000000 ",
    "00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 08000300 00000000 ",
    "08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 00000000 08000a00 ",
    "00000000 80000580 0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 00000000 00000000 ",
    "0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 08000300 00000000 08000400 ",
    "00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 00000000 08000a00 00000000 ",
    "80000680 0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 00000000 00000000 0c000400 ",
    "00000000 00000000 4c000600 08000100 00000000 08000200 00000000 08000300 00000000 08000400 00000000 ",
    "08000500 00000000 08000600 00000000 08000800 00000000 08000900 00000000 08000a00 00000000 80000780 ",
    "0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 00000000 00000000 0c000400 00000000 ",
    "00000000 4c000600 08000100 00000000 08000200 00000000 08000300 00000000 08000400 00000000 08000500 ",
    "00000000 08000600 00000000 08000800 00000000 08000900 00000000 08000a00 00000000 80000880 0c000100 ",
    "00000000 00000000 0c000200 00000000 00000000 0c000300 00000000 00000000 0c000400 00000000 00000000 ",
    "4c000600 08000100 00000000 08000200 00000000 08000300 00000000 08000400 00000000 08000500 00000000 ",
    "08000600 00000000 08000800 00000000 08000900 00000000 08000a00 00000000 80000980 0c000100 00000000 ",
    "00000000 0c000200 00000000 00000000 0c000300 00000000 00000000 0c000400 00000000 00000000 4c000600 ",
    "08000100 00000000 08000200 00000000 08000300 00000000 08000400 00000000 08000500 00000000 08000600 ",
    "00000000 08000800 00000000 08000900 00000000 08000a00 00000000 80000a80 0c000100 00000000 00000000 ",
    "0c000200 00000000 00000000 0c000300 00000000 00000000 0c000400 00000000 00000000 4c000600 08000100 ",
    "00000000 08000200 00000000 08000300 00000000 08000400 00000000 08000500 00000000 08000600 00000000 ",
    "08000800 00000000 08000900 00000000 08000a00 00000000 80000b80 0c000100 00000000 00000000 0c000200 ",
    "00000000 00000000 0c000300 00000000 00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 ",
    "08000200 00000000 08000300 00000000 08000400 00000000 08000500 00000000 08000600 00000000 08000800 ",
    "00000000 08000900 00000000 08000a00 00000000 80000c80 0c000100 00000000 00000000 0c000200 00000000 ",
    "00000000 0c000300 00000000 00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 ",
    "00000000 08000300 00000000 08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 ",
    "08000900 00000000 08000a00 00000000 80000d80 0c000100 00000000 00000000 0c000200 00000000 00000000 ",
    "0c000300 00000000 00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 ",
    "08000300 00000000 08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 ",
    "00000000 08000a00 00000000 80000e80 0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 ",
    "00000000 00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 08000300 ",
    "00000000 08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 00000000 ",
    "08000a00 00000000 80000f80 0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 00000000 ",
    "00000000 0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 08000300 00000000 ",
    "08000400 00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 00000000 08000a00 ",
    "00000000 80001080 0c000100 00000000 00000000 0c000200 00000000 00000000 0c000300 00000000 00000000 ",
    "0c000400 00000000 00000000 4c000600 08000100 00000000 08000200 00000000 08000300 00000000 08000400 ",
    "00000000 08000500 00000000 08000600 00000000 08000800 00000000 08000900 00000000 08000a00 00000000 ",
    "34001180 0c000100 00000000 00000000 0c000200 06000000 00000000 0c000300 00000000 00000000 0c000400 ",
    "00000000 00000000"
);

/// A station dump's entry whose attributes are `bytes`, as wl-nl80211 decodes it; `None` if it
/// cannot, which fails the dump (`ScrapeError::StationDump`).
fn decoded(bytes: &[u8]) -> Option<Nl80211Message> {
    let header = GenlHeader {
        cmd: u8::from(Nl80211Command::NewStation),
        version: 1,
    };
    Nl80211Message::parse_with_param(bytes, header).ok()
}

#[test]
fn the_kernels_station_dump_gives_the_peer_and_what_the_kernel_measured() {
    // The recorded reply's generic netlink header: NL80211_CMD_NEW_STATION (19), version 1.
    let bytes = recorded_bytes(STATION);
    let (header, attributes) = bytes.split_at(4);
    assert_eq!(header, [19, 1, 0, 0]);
    let entry = decoded(attributes).expect("wl-nl80211 decodes the kernel's mesh station");
    // The attribute wl-nl80211 refused before 1.0.0-rc6, which it reads as a u32 (ADR-168).
    let info = entry.attributes.iter().find_map(|attribute| {
        if let Nl80211Attr::StaInfo(info) = attribute {
            Some(info)
        } else {
            None
        }
    });
    assert!(
        info.expect("station information")
            .contains(&Nl80211StaInfo::AirtimeLinkMetric(0xb7)),
        "{info:?}"
    );
    assert_eq!(
        stations([&entry]).expect("a station"),
        [Station {
            address: "02:73:00:04:00:24".parse().expect("a MAC"),
            info: StationInfo {
                plink: Some(Plink::Established),
                signal: Some(Signal::from_dbm(-68)),
                signal_avg: Some(Signal::from_dbm(-68)),
                expected_throughput: Some(Throughput::from_kbps(44_812)),
                // 120.0 Mb/s (MCS 5, 40 MHz, short GI) and 36.0 Mb/s.
                tx_bitrate: Some(Bitrate::from_100kbps(1200)),
                rx_bitrate: Some(Bitrate::from_100kbps(360)),
                inactive: Some(Duration::from_millis(91)),
                tx_packets: Some(510),
                tx_retries: Some(1087),
                tx_failed: Some(69),
                rx_packets: Some(2099),
            },
        }]
    );
}

/// A station entry of `address` whose station information is `info`.
fn entry(address: Option<[u8; 6]>, info: Option<Vec<Nl80211StaInfo>>) -> Nl80211Message {
    let mut attributes: Vec<Nl80211Attr> = address.map(Nl80211Attr::Mac).into_iter().collect();
    attributes.extend(info.map(Nl80211Attr::StaInfo));
    Nl80211Message::new(Nl80211Command::NewStation, attributes)
}

const ADDRESS: [u8; 6] = [2, 0x73, 0, 4, 0, 0x24];

#[test]
fn a_station_the_kernel_has_measured_nothing_of_yet_has_its_address_alone() {
    let fresh = entry(Some(ADDRESS), Some(Vec::new()));
    assert_eq!(
        stations([&fresh]).expect("a station"),
        [Station {
            address: MacAddress::new(ADDRESS),
            info: StationInfo {
                plink: None,
                signal: None,
                signal_avg: None,
                expected_throughput: None,
                tx_bitrate: None,
                rx_bitrate: None,
                inactive: None,
                tx_packets: None,
                tx_retries: None,
                tx_failed: None,
                rx_packets: None,
            },
        }]
    );
}

#[test]
fn each_station_attribute_goes_to_its_own_field() {
    let info = vec![
        Nl80211StaInfo::InactiveTime(11),
        Nl80211StaInfo::PeerLinkState(Nl80211PeerLinkState::OpenReceived),
        Nl80211StaInfo::Signal(-50),
        // The 16-bit rate comes with the 32-bit one, which is the one read.
        Nl80211StaInfo::TxBitrate(vec![
            Nl80211RateInfo::Bitrate(9),
            Nl80211RateInfo::Bitrate32(12),
        ]),
        Nl80211StaInfo::RxPackets(13),
        Nl80211StaInfo::TxPackets(14),
        Nl80211StaInfo::TxRetries(15),
        Nl80211StaInfo::TxFailed(16),
        Nl80211StaInfo::SignalAvg(-51),
        Nl80211StaInfo::RxBitrate(vec![Nl80211RateInfo::Bitrate32(17)]),
        Nl80211StaInfo::ExpectedThroughput(18),
        Nl80211StaInfo::AirtimeLinkMetric(19),
    ];
    assert_eq!(
        stations([&entry(Some(ADDRESS), Some(info))]).expect("a station"),
        [Station {
            address: MacAddress::new(ADDRESS),
            info: StationInfo {
                plink: Some(Plink::OpenReceived),
                signal: Some(Signal::from_dbm(-50)),
                signal_avg: Some(Signal::from_dbm(-51)),
                expected_throughput: Some(Throughput::from_kbps(18)),
                tx_bitrate: Some(Bitrate::from_100kbps(12)),
                rx_bitrate: Some(Bitrate::from_100kbps(17)),
                inactive: Some(Duration::from_millis(11)),
                tx_packets: Some(14),
                tx_retries: Some(15),
                tx_failed: Some(16),
                rx_packets: Some(13),
            },
        }]
    );
}

#[test]
fn a_rate_without_its_32_bit_form_is_no_rate() {
    let info = vec![Nl80211StaInfo::TxBitrate(vec![Nl80211RateInfo::Bitrate(
        12,
    )])];
    let read = stations([&entry(Some(ADDRESS), Some(info))]).expect("a station");
    assert_eq!(read[0].info.tx_bitrate, None);
}

#[rstest]
// `enum nl80211_plink_state`'s numbers, as wl-nl80211 reads them.
#[case::listen(0, Plink::Listen)]
#[case::open_sent(1, Plink::OpenSent)]
#[case::open_received(2, Plink::OpenReceived)]
#[case::confirm_received(3, Plink::ConfirmReceived)]
#[case::established(4, Plink::Established)]
#[case::holding(5, Plink::Holding)]
#[case::blocked(6, Plink::Blocked)]
fn every_peer_link_state_of_the_kernels_enum_is_read(#[case] value: u8, #[case] expected: Plink) {
    let info = vec![Nl80211StaInfo::PeerLinkState(value.into())];
    let read = stations([&entry(Some(ADDRESS), Some(info))]).expect("a station");
    assert_eq!(read[0].info.plink, Some(expected));
}

#[test]
fn a_peer_link_state_past_the_kernels_enum_is_refused() {
    let info = vec![Nl80211StaInfo::PeerLinkState(7.into())];
    let refused = stations([&entry(Some(ADDRESS), Some(info))]).expect_err("refused");
    assert_eq!(refused.kind(), StationErrorKind::Plink);
    assert_eq!(
        refused.to_string(),
        "a station whose peer link state is 7, which this code does not know"
    );
}

#[rstest]
#[case::an_interface_entry(
    Nl80211Message::new(
        Nl80211Command::NewInterface,
        entry(Some(ADDRESS), Some(Vec::new())).attributes
    ),
    StationErrorKind::Command,
    "an entry of command 7, not a station"
)]
#[case::no_address(
    entry(None, Some(Vec::new())),
    StationErrorKind::NoAddress,
    "a station without its address"
)]
#[case::no_station_information(
    entry(Some(ADDRESS), None),
    StationErrorKind::NoInfo,
    "a station without its information"
)]
fn a_station_entry_that_is_not_what_was_asked_is_refused_with_its_kind(
    #[case] reply: Nl80211Message,
    #[case] kind: StationErrorKind,
    #[case] refused: &str,
) {
    let error = stations([&reply]).expect_err("refused");
    assert_eq!(
        (error.kind(), error.to_string()),
        (kind, refused.to_owned())
    );
}

#[test]
fn the_kinds_of_station_errors_print_as_their_labels_and_parse_back() {
    assert_text_forms::<StationErrorKind>(&[
        "station-command",
        "station-no-address",
        "station-no-info",
        "station-plink-unknown",
    ]);
}

/// The attributes of a station entry of [`ADDRESS`] whose station information is `info`, each as
/// it is, whatever its length; the kinds are wl-nl80211's.
fn entry_bytes(info: &[DefaultNla]) -> Vec<u8> {
    let mut value = Vec::new();
    info.emit(&mut value).expect("emitted");
    let attributes = [
        DefaultNla::new(Nl80211Attr::Mac(ADDRESS).kind(), ADDRESS.to_vec()),
        DefaultNla::new(Nl80211Attr::StaInfo(Vec::new()).kind(), value),
    ];
    let mut bytes = Vec::new();
    attributes.emit(&mut bytes).expect("emitted");
    bytes
}

#[rstest]
#[case::a_two_byte_signal(DefaultNla::new(
    Nl80211StaInfo::Signal(0).kind(),
    vec![0xbc, 0]
))]
#[case::a_rate_that_is_not_attributes(DefaultNla::new(
    Nl80211StaInfo::TxBitrate(Vec::new()).kind(),
    vec![9, 0, 1]
))]
fn a_station_entry_wl_nl80211_cannot_decode_fails_the_dump(#[case] attribute: DefaultNla) {
    assert!(decoded(&entry_bytes(&[])).is_some_and(|fresh| stations([&fresh]).is_ok()));
    assert_eq!(decoded(&entry_bytes(&[attribute])), None);
}

/// What every station read holds, whatever it was read from: its address, one of the entry's; and
/// every refusal its reason.
fn refused_or_read(entry: &Nl80211Message) -> Result<(), TestCaseError> {
    let info = entry.attributes.iter().find_map(|attribute| {
        if let Nl80211Attr::StaInfo(info) = attribute {
            Some(info)
        } else {
            None
        }
    });
    match stations([entry]) {
        Ok(read) => {
            prop_assert_eq!(read.len(), 1);
            prop_assert!(
                entry
                    .attributes
                    .contains(&Nl80211Attr::Mac(read[0].address.octets()))
            );
        }
        Err(StationError::Command(command)) => {
            prop_assert_ne!(command, u8::from(Nl80211Command::NewStation));
        }
        Err(StationError::NoAddress) => prop_assert!(
            !entry
                .attributes
                .iter()
                .any(|attribute| matches!(attribute, Nl80211Attr::Mac(_)))
        ),
        Err(StationError::NoInfo) => prop_assert!(info.is_none()),
        Err(StationError::Plink(state)) => {
            prop_assert!(plink(state.into()).is_none());
            let unknown = Nl80211StaInfo::PeerLinkState(state.into());
            prop_assert!(info.is_some_and(|info| info.contains(&unknown)));
        }
    }
    Ok(())
}

/// Station entries of any command, with or without their address and station information, which
/// holds any of the attributes this code reads, with any values, and one it does not.
fn entries() -> impl Strategy<Value = Nl80211Message> {
    let rate = prop::collection::vec(
        prop_oneof![
            any::<u32>().prop_map(Nl80211RateInfo::Bitrate32),
            any::<u16>().prop_map(Nl80211RateInfo::Bitrate),
        ],
        0..3,
    );
    let measure = prop_oneof![
        any::<u32>().prop_map(Nl80211StaInfo::InactiveTime),
        any::<u8>().prop_map(|state| Nl80211StaInfo::PeerLinkState(state.into())),
        any::<i8>().prop_map(Nl80211StaInfo::Signal),
        any::<i8>().prop_map(Nl80211StaInfo::SignalAvg),
        any::<u32>().prop_map(Nl80211StaInfo::RxPackets),
        any::<u32>().prop_map(Nl80211StaInfo::TxPackets),
        any::<u32>().prop_map(Nl80211StaInfo::TxRetries),
        any::<u32>().prop_map(Nl80211StaInfo::TxFailed),
        any::<u32>().prop_map(Nl80211StaInfo::ExpectedThroughput),
        any::<u32>().prop_map(Nl80211StaInfo::AirtimeLinkMetric),
        rate.clone().prop_map(Nl80211StaInfo::TxBitrate),
        rate.prop_map(Nl80211StaInfo::RxBitrate),
    ];
    (
        prop::sample::select(vec![
            Nl80211Command::NewStation,
            Nl80211Command::GetStation,
            Nl80211Command::NewInterface,
        ]),
        prop::option::of(any::<[u8; 6]>()),
        prop::option::of(prop::collection::vec(measure, 0..12)),
    )
        .prop_map(|(command, address, info)| {
            let mut attributes: Vec<Nl80211Attr> =
                address.map(Nl80211Attr::Mac).into_iter().collect();
            attributes.extend(info.map(Nl80211Attr::StaInfo));
            Nl80211Message::new(command, attributes)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn any_bytes_are_no_entry_or_a_station_entry_refused_or_read(
        bytes in prop::collection::vec(any::<u8>(), 0..256),
    ) {
        if let Some(entry) = decoded(&bytes) {
            refused_or_read(&entry)?;
        }
    }

    #[test]
    fn the_kernels_station_entry_changed_is_no_entry_or_refused_or_read(
        bytes in changed(recorded_bytes(STATION)[4..].to_vec()),
    ) {
        if let Some(entry) = decoded(&bytes) {
            refused_or_read(&entry)?;
        }
    }

    #[test]
    fn a_station_entry_with_any_attributes_is_refused_for_its_reason_or_read(entry in entries()) {
        refused_or_read(&entry)?;
    }
}
