// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of nl80211's replies: the kernel's own, recorded, and made-up ones for what it does not
//! send every run.

use netlink_packet_core::DefaultNla;
use proptest::prelude::*;
use skein_common::identity::MacAddress;
use strum::VariantArray as _;
use wl_nl80211::Nl80211Command;

use super::*;
use crate::testbed::fakes;
use crate::testbed::genl::{changed, recorded, recorded_bytes, reply_of};

fn reply(attributes: Vec<Nl80211Attr>) -> Nl80211Message {
    Nl80211Message {
        cmd: Nl80211Command::NewInterface,
        attributes,
    }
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
                5,
                Some(Channel {
                    frequency: Khz::from_mhz(5660),
                    width: Some(Width::Mhz40),
                    center1: Some(Khz::from_mhz(5670)),
                })
            ),
            Interface::new(Band::Mesh24, 4, None),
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
    let log = fakes::logged(|| read = interfaces(&replies));
    (read, log)
}

/// The interface [`on`] reads, at index 5 on `mesh5`: on `frequency`, with its centre on
/// `center1` if any.
fn mesh5_on(frequency: Khz, center1: Option<Khz>) -> Interface {
    Interface::new(
        Band::Mesh5,
        5,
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

#[test]
fn an_interface_on_a_frequency_a_u32_of_khz_does_not_hold_is_left_out_and_logged() {
    for (frequency, center1) in [(4_294_968, 5670), (u32::MAX, u32::MAX)] {
        let (read, log) = on(frequency, center1);
        assert_eq!(read, [], "{frequency} MHz");
        assert!(
            log.contains(&format!(
                "an interface on a frequency beyond u32 kHz is left out \
                 interface=mesh5 index=5 mhz={frequency}"
            )),
            "{frequency} MHz: {log}"
        );
    }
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

#[test]
fn a_width_the_kernel_left_out_or_this_code_does_not_know_is_none() {
    for (case, width) in [
        ("left out", None),
        (
            "a number nl80211 does not have yet",
            Some(Nl80211ChannelWidth::Other(14)),
        ),
        (
            "MHz nl80211 has no width of",
            Some(Nl80211ChannelWidth::Mhz(60)),
        ),
    ] {
        assert_eq!(width_of(width), None, "{case}");
    }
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

#[test]
fn the_kernels_station_dump_gives_the_peer_and_what_the_kernel_measured() {
    let station: Message<Nl80211> = recorded(STATION);
    assert_eq!(
        stations(&[station]).expect("a station"),
        [Station {
            address: "02:73:00:04:00:24".parse().expect("a MAC"),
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
        }]
    );
}

#[test]
fn the_request_dumps_one_interfaces_stations() {
    let request = station_dump(7);
    assert_eq!(request.command(), NL80211_CMD_GET_STATION);
    assert_eq!(request.attributes(), [u32_attr(NL80211_ATTR_IFINDEX, 7)]);
}

/// A station entry of `address` whose station information is `info`.
fn entry(address: Option<[u8; 6]>, info: Option<Vec<DefaultNla>>) -> Message<Nl80211> {
    let mut attributes: Vec<DefaultNla> = address
        .map(|octets| DefaultNla::new(NL80211_ATTR_MAC, octets.to_vec()))
        .into_iter()
        .collect();
    if let Some(info) = info {
        attributes.push(DefaultNla::new(NL80211_ATTR_STA_INFO, nest(&info)));
    }
    Message::new(NL80211_CMD_NEW_STATION, attributes)
}

/// `attributes` as a nested attribute's value.
fn nest(attributes: &[DefaultNla]) -> Vec<u8> {
    use netlink_packet_core::Emitable as _;
    let mut bytes = vec![0; attributes.buffer_len()];
    attributes.emit(&mut bytes);
    bytes
}

const ADDRESS: [u8; 6] = [2, 0x73, 0, 4, 0, 0x24];

#[test]
fn a_station_the_kernel_has_measured_nothing_of_yet_has_its_address_alone() {
    let fresh = entry(Some(ADDRESS), Some(Vec::new()));
    assert_eq!(
        stations(&[fresh]).expect("a station"),
        [Station {
            address: MacAddress::new(ADDRESS),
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
        }]
    );
}

#[test]
fn each_station_attribute_goes_to_its_own_field() {
    let rate = |value: u32| nest(&[u32_attr(NL80211_RATE_INFO_BITRATE32, value)]);
    let info = vec![
        u32_attr(NL80211_STA_INFO_INACTIVE_TIME, 11),
        DefaultNla::new(NL80211_STA_INFO_PLINK_STATE, vec![2]),
        DefaultNla::new(NL80211_STA_INFO_SIGNAL, (-50_i8).to_ne_bytes().to_vec()),
        DefaultNla::new(NL80211_STA_INFO_TX_BITRATE, rate(12)),
        u32_attr(NL80211_STA_INFO_RX_PACKETS, 13),
        u32_attr(NL80211_STA_INFO_TX_PACKETS, 14),
        u32_attr(NL80211_STA_INFO_TX_RETRIES, 15),
        u32_attr(NL80211_STA_INFO_TX_FAILED, 16),
        DefaultNla::new(NL80211_STA_INFO_SIGNAL_AVG, (-51_i8).to_ne_bytes().to_vec()),
        DefaultNla::new(NL80211_STA_INFO_RX_BITRATE, rate(17)),
        u32_attr(NL80211_STA_INFO_EXPECTED_THROUGHPUT, 18),
    ];
    assert_eq!(
        stations(&[entry(Some(ADDRESS), Some(info))]).expect("a station"),
        [Station {
            address: MacAddress::new(ADDRESS),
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
        }]
    );
}

#[test]
fn every_peer_link_state_of_the_kernels_enum_is_read_and_none_past_it() {
    let states = [
        Plink::Listen,
        Plink::OpenSent,
        Plink::OpenReceived,
        Plink::ConfirmReceived,
        Plink::Established,
        Plink::Holding,
        Plink::Blocked,
    ];
    for (value, expected) in (0_u8..).zip(states) {
        let info = vec![DefaultNla::new(NL80211_STA_INFO_PLINK_STATE, vec![value])];
        let read = stations(&[entry(Some(ADDRESS), Some(info))]).expect("a station");
        assert_eq!(read[0].plink, Some(expected), "{value}");
    }
    let info = vec![DefaultNla::new(NL80211_STA_INFO_PLINK_STATE, vec![7])];
    let refused = stations(&[entry(Some(ADDRESS), Some(info))]).expect_err("refused");
    assert_eq!(refused.kind(), "attribute-value");
    assert_eq!(
        refused.to_string(),
        "command 19's attribute 21.6 has an unknown value"
    );
}

#[test]
fn a_station_entry_that_is_not_what_was_asked_is_refused() {
    let short_signal = vec![DefaultNla::new(NL80211_STA_INFO_SIGNAL, vec![0xbc, 0])];
    let garbled_rate = vec![DefaultNla::new(NL80211_STA_INFO_TX_BITRATE, vec![9, 0, 1])];
    for (case, reply, kind) in [
        (
            "an interface entry",
            Message::new(
                7,
                entry(Some(ADDRESS), Some(Vec::new())).attributes().to_vec(),
            ),
            "reply-command",
        ),
        (
            "no address",
            entry(None, Some(Vec::new())),
            "attribute-missing",
        ),
        (
            "no station information",
            entry(Some(ADDRESS), None),
            "attribute-missing",
        ),
        (
            "a two-byte signal",
            entry(Some(ADDRESS), Some(short_signal)),
            "attribute-malformed",
        ),
        (
            "a rate that is not attributes",
            entry(Some(ADDRESS), Some(garbled_rate)),
            "attribute-nested",
        ),
    ] {
        let refused = stations(&[reply]).expect_err(case);
        assert_eq!(refused.kind(), kind, "{case}: {refused:?}");
    }
}

/// What every station read holds, whatever it was read from: the address it has, 6 bytes.
fn refused_or_read(reply: &Message<Nl80211>) -> Result<(), TestCaseError> {
    if let Ok(read) = stations(std::slice::from_ref(reply)) {
        prop_assert_eq!(read.len(), 1);
        let entry = Reader::of(reply, NL80211_CMD_NEW_STATION).expect("a station entry");
        prop_assert_eq!(
            entry.address(NL80211_ATTR_MAC).ok().flatten(),
            Some(read[0].address)
        );
    }
    Ok(())
}

/// Attributes of `kinds`, each with any value of up to `length` bytes.
fn attributes(kinds: Vec<u16>, length: usize) -> impl Strategy<Value = Vec<DefaultNla>> {
    let attribute = (
        prop::sample::select(kinds),
        prop::collection::vec(any::<u8>(), 0..=length),
    )
        .prop_map(|(kind, value)| DefaultNla::new(kind, value));
    prop::collection::vec(attribute, 0..12)
}

/// Station entries of any command, with the attributes the kernel puts, each of any length: a rate
/// nested, the station information nested with them.
fn entries() -> impl Strategy<Value = Message<Nl80211>> {
    let rate = attributes(vec![NL80211_RATE_INFO_BITRATE32, 1, 2], 6).prop_map(|rate| nest(&rate));
    let measure = attributes(
        vec![
            NL80211_STA_INFO_INACTIVE_TIME,
            NL80211_STA_INFO_PLINK_STATE,
            NL80211_STA_INFO_SIGNAL,
            NL80211_STA_INFO_RX_PACKETS,
            NL80211_STA_INFO_TX_PACKETS,
            NL80211_STA_INFO_TX_RETRIES,
            NL80211_STA_INFO_TX_FAILED,
            NL80211_STA_INFO_SIGNAL_AVG,
            NL80211_STA_INFO_EXPECTED_THROUGHPUT,
        ],
        6,
    );
    let rates = prop::collection::vec(
        (
            prop::sample::select(vec![
                NL80211_STA_INFO_TX_BITRATE,
                NL80211_STA_INFO_RX_BITRATE,
            ]),
            prop_oneof![rate, prop::collection::vec(any::<u8>(), 0..8)],
        ),
        0..3,
    );
    let info = (measure, rates).prop_map(|(mut info, rates)| {
        info.extend(
            rates
                .into_iter()
                .map(|(kind, rate)| DefaultNla::new(kind, rate)),
        );
        nest(&info)
    });
    (
        prop::sample::select(vec![NL80211_CMD_NEW_STATION, NL80211_CMD_GET_STATION]),
        prop::option::of(prop::collection::vec(any::<u8>(), 0..8)),
        prop::option::of(info),
    )
        .prop_map(|(command, address, info)| {
            let mut attributes: Vec<DefaultNla> = address
                .map(|octets| DefaultNla::new(NL80211_ATTR_MAC, octets))
                .into_iter()
                .collect();
            attributes.extend(info.map(|info| DefaultNla::new(NL80211_ATTR_STA_INFO, info)));
            Message::new(command, attributes)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn any_bytes_are_no_attributes_or_a_station_entry_refused_or_read(
        bytes in prop::collection::vec(any::<u8>(), 0..256),
    ) {
        if let Some(reply) = reply_of(NL80211_CMD_NEW_STATION, &bytes) {
            refused_or_read(&reply)?;
        }
    }

    #[test]
    fn the_kernels_station_entry_changed_is_no_attributes_or_refused_or_read(
        bytes in changed(recorded_bytes(STATION)[4..].to_vec()),
    ) {
        if let Some(reply) = reply_of(NL80211_CMD_NEW_STATION, &bytes) {
            refused_or_read(&reply)?;
        }
    }

    #[test]
    fn a_station_entry_with_any_attributes_of_any_length_is_refused_or_read(entry in entries()) {
        refused_or_read(&entry)?;
    }
}
