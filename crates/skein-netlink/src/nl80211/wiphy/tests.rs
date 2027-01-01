// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The wiphy requests against bytes written from the kernel's headers, and a channel's `card_max`
//! in wiphy dumps.

use std::fs::File;
use std::os::fd::AsFd as _;

use netlink_packet_generic::{GenlFamily, GenlMessage};
use rstest::rstest;
use skein_common::testing::assert_text_forms;
use wl_nl80211::{Nl80211Band, Nl80211BandType, Nl80211Command};

use super::*;
use crate::genl::testing::{emitted, header};

/// A file whose descriptor stands for a namespace's: the request carries only its number.
fn netns() -> File {
    File::open("/dev/null").expect("/dev/null")
}

#[test]
fn a_radio_moves_by_its_wiphy_index_into_the_namespace_of_a_file_descriptor() {
    let netns = netns();
    let message = set_wiphy_netns(Wiphy(3), netns.as_fd());
    let fd = u32::try_from(netns.as_raw_fd()).expect("an open descriptor");
    let expected = [
        // NL80211_ATTR_WIPHY = 1, NL80211_ATTR_NETNS_FD = 219.
        header(4, 1),
        3_u32.to_ne_bytes().to_vec(),
        header(4, 219),
        fd.to_ne_bytes().to_vec(),
    ]
    .concat();
    assert_eq!(emitted(&message), expected);
    // NL80211_CMD_SET_WIPHY_NETNS = 49, version 1, family nl80211.
    let message = GenlMessage::from_payload(message);
    assert_eq!((message.header.cmd, message.header.version), (49, 1));
    assert_eq!(<Message<Nl80211> as GenlFamily>::family_name(), "nl80211");
}

/// A channel at `mhz` with `extra` attributes.
fn channel(index: u16, mhz: u32, extra: Vec<Nl80211FrequencyAttr>) -> Nl80211Frequency {
    let mut attributes = vec![Nl80211FrequencyAttr::Freq(mhz)];
    attributes.extend(extra);
    Nl80211Frequency::new(index, attributes)
}

/// One message of a split wiphy dump: a band with these channels.
fn message(kind: Nl80211BandType, channels: Vec<Nl80211Frequency>) -> Nl80211Message {
    Nl80211Message::new(
        Nl80211Command::NewWiphy,
        vec![
            Nl80211Attr::Wiphy(3),
            Nl80211Attr::WiphyBands(vec![Nl80211Band::new(
                kind,
                vec![Nl80211BandAttr::Freqs(channels)],
            )]),
        ],
    )
}

fn power(mbm: u32) -> Nl80211FrequencyAttr {
    Nl80211FrequencyAttr::MaxTxPower(mbm)
}

/// A dump as hwsim's under the IT regdb (simhost): 2.4 GHz split over two messages at 20 dBm,
/// 5 GHz at 27 dBm with 5660 MHz a DFS channel, and 2484 MHz disabled.
fn dump() -> Vec<Nl80211Message> {
    vec![
        Nl80211Message::new(
            Nl80211Command::NewWiphy,
            vec![
                Nl80211Attr::Wiphy(3),
                Nl80211Attr::WiphyName("skein-1-mesh24".into()),
            ],
        ),
        message(
            Nl80211BandType::Band2GHz,
            vec![
                channel(0, 2412, vec![power(2000)]),
                channel(1, 2417, vec![power(2000)]),
            ],
        ),
        message(
            Nl80211BandType::Band2GHz,
            vec![
                channel(2, 2472, vec![power(2000)]),
                channel(3, 2484, vec![Nl80211FrequencyAttr::Disabled, power(2000)]),
            ],
        ),
        message(
            Nl80211BandType::Band5GHz,
            vec![
                channel(0, 5500, vec![Nl80211FrequencyAttr::Radar, power(2700)]),
                channel(1, 5660, vec![Nl80211FrequencyAttr::Radar, power(2750)]),
                channel(2, 5700, vec![Nl80211FrequencyAttr::Radar]),
            ],
        ),
    ]
}

#[rstest]
#[case::listed_in_the_first_message(2412, Ok(20))]
#[case::listed_in_the_second_message(2472, Ok(20))]
#[case::on_5_ghz(5500, Ok(27))]
// 27.5 dBm: the card allows no more than 27.
#[case::at_27_5_dbm(5660, Ok(27))]
// Disabled, without a power, or not listed: nothing, and why.
#[case::disabled(2484, Err(NoChannelMax::Disabled))]
#[case::without_a_power(5700, Err(NoChannelMax::NoPower))]
#[case::not_listed(5180, Err(NoChannelMax::NotListed))]
fn a_channels_power_is_found_in_whichever_message_lists_it_in_whole_dbm_rounded_down(
    #[case] mhz: u32,
    #[case] expected: Result<u8, NoChannelMax>,
) {
    assert_eq!(
        card_max(&dump(), Khz::from_mhz(mhz)).map(TxLevel::dbm),
        expected
    );
}

#[test]
fn the_kinds_of_no_card_max_print_as_their_labels_and_parse_back() {
    assert_text_forms::<NoChannelMaxKind>(&[
        "channel-not-listed",
        "channel-disabled",
        "channel-no-power",
    ]);
}

#[test]
fn a_channel_off_the_mhz_grid_is_another_channel_and_a_huge_power_saturates() {
    let dump = vec![message(
        Nl80211BandType::Band2GHz,
        vec![
            channel(
                0,
                2412,
                vec![Nl80211FrequencyAttr::Offset(500), power(1000)],
            ),
            channel(1, 2417, vec![power(u32::MAX)]),
        ],
    )];
    assert_eq!(
        card_max(&dump, Khz::from_mhz(2412)),
        Err(NoChannelMax::NotListed)
    );
    assert_eq!(
        card_max(&dump, Khz::from_khz(2_412_500)).map(TxLevel::dbm),
        Ok(10)
    );
    assert_eq!(
        card_max(&dump, Khz::from_mhz(2417)).map(TxLevel::dbm),
        Ok(255)
    );
}

#[rstest]
#[case::on_the_mhz_grid(Some(2412), None, Some(2_412_000))]
#[case::off_it_by_its_offset(Some(2412), Some(500), Some(2_412_500))]
#[case::at_the_last_u32_khz(Some(4_294_967), Some(295), Some(u32::MAX))]
#[case::past_u32_khz_by_its_mhz(Some(4_294_968), None, None)]
#[case::past_u32_khz_by_its_offset(Some(4_294_967), Some(296), None)]
#[case::without_its_mhz(None, Some(500), None)]
fn a_channels_centre_is_its_mhz_and_its_khz_offset_up_to_u32_khz(
    #[case] mhz: Option<u32>,
    #[case] offset: Option<u32>,
    #[case] khz: Option<u32>,
) {
    let attributes = mhz
        .map(Nl80211FrequencyAttr::Freq)
        .into_iter()
        .chain(offset.map(Nl80211FrequencyAttr::Offset))
        .collect();
    assert_eq!(
        centre(&Nl80211Frequency::new(0, attributes)),
        khz.map(Khz::from_khz)
    );
}
