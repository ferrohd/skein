// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The messages against bytes written from the kernel's headers: a netlink attribute is a 16-bit
//! length (header included) and a 16-bit type, both in host order, then the value, padded to 4 bytes
//! (`include/uapi/linux/netlink.h`); `NLA_U32` values are in host order.

use std::fs::File;
use std::os::fd::AsFd as _;

use netlink_packet_core::{DoneMessage, Nla as _};
use nix::errno::Errno;
use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::testing::{emitted, header};
use super::*;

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

#[rstest]
// `netlink_ack` (net/netlink/af_netlink.c) sends the command's return value as the code: 0 (no
// code) or hwsim's radio ID on success, a negative errno on failure.
#[case::no_code(0, Ok(0))]
#[case::radio_1(1, Ok(1))]
#[case::radio_41(41, Ok(41))]
#[case::errno_17(-17, Err(Some(17)))]
#[case::errno_1(-1, Err(Some(1)))]
fn an_acknowledgement_is_the_commands_result_and_a_negative_code_is_the_kernels_refusal(
    #[case] code: i32,
    #[case] expected: Result<u32, Option<i32>>,
) {
    let ack = ErrorMessage::new(code, Vec::new(), Vec::new());
    let outcome = acknowledgement(&ack).map_err(|e| {
        let NetlinkError::Refused(source) = e else {
            panic!("not a refusal: {e:?}");
        };
        Some(source)
    });
    assert_eq!(outcome, expected.map_err(|e| e.map(Errno::from_raw)));
}

/// A dump's answer `payload` as [`dumped`] reads it: the reply's command, or the refusal's errno.
fn dumped_as(payload: NetlinkPayload<GenlMessage<Message<Nl80211>>>) -> Result<Option<u8>, Errno> {
    dumped(payload)
        .map(|reply| reply.map(|reply| reply.command()))
        .map_err(|e| {
            let NetlinkError::Refused(source) = e else {
                panic!("not a refusal: {e:?}");
            };
            source
        })
}

#[rstest]
#[case::a_reply(
    NetlinkPayload::InnerMessage(GenlMessage::from_payload(set_wiphy_netns(
        Wiphy(3),
        netns().as_fd()
    ))),
    Ok(Some(49))
)]
#[case::an_acknowledgement(
    NetlinkPayload::Error(ErrorMessage::new(0, Vec::new(), Vec::new())),
    Ok(None)
)]
// The kernel refuses a dump with an error (`netlink_ack`), here ENODEV, and puts the error that cut
// one short in its end, as its code (`netlink_dump_done`, net/netlink/af_netlink.c), here EINTR.
#[case::a_refusal(
    NetlinkPayload::Error(ErrorMessage::new(-19, Vec::new(), Vec::new())),
    Err(19)
)]
#[case::an_end_with_an_error(NetlinkPayload::Done(DoneMessage::new(-4)), Err(4))]
#[case::an_end_without_one(NetlinkPayload::Done(DoneMessage::new(0)), Ok(None))]
#[case::an_end_without_a_code(NetlinkPayload::Done(DoneMessage::empty()), Ok(None))]
#[case::a_noop(NetlinkPayload::Noop, Ok(None))]
fn a_dumps_answer_is_its_replies_unless_the_kernel_refused_the_dump_or_ended_it_with_an_error(
    #[case] payload: NetlinkPayload<GenlMessage<Message<Nl80211>>>,
    #[case] expected: Result<Option<u8>, i32>,
) {
    assert_eq!(dumped_as(payload), expected.map_err(Errno::from_raw));
}

#[test]
fn a_reply_keeps_its_command_and_attributes() {
    let sent = set_wiphy_netns(Wiphy(3), netns().as_fd());
    let bytes = emitted(&sent);
    let header = GenlHeader {
        cmd: 49,
        version: 1,
    };
    let parsed = Message::<Nl80211>::parse_with_param(&bytes, header).expect("parses");
    assert_eq!(parsed.command, 49);
    assert_eq!(
        parsed
            .attributes
            .iter()
            .map(|a| (a.kind(), a.value().len()))
            .collect::<Vec<_>>(),
        [(1, 4), (219, 4)]
    );
    assert_eq!(emitted(&parsed), bytes);
}

mod card_max {
    use wl_nl80211::{Nl80211Band, Nl80211BandType, Nl80211Command};

    use super::*;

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

    #[rstest]
    #[case::not_listed(NoChannelMax::NotListed, NoChannelMaxKind::NotListed)]
    #[case::disabled(NoChannelMax::Disabled, NoChannelMaxKind::Disabled)]
    #[case::without_a_power(NoChannelMax::NoPower, NoChannelMaxKind::NoPower)]
    fn each_reason_for_no_card_max_has_its_own_kind(
        #[case] reason: NoChannelMax,
        #[case] kind: NoChannelMaxKind,
    ) {
        assert_eq!(reason.kind(), kind);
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
}
