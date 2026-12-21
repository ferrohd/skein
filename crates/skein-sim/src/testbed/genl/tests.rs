// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The messages against bytes written from the kernel's headers: a netlink attribute is a 16-bit
//! length (header included) and a 16-bit type, both in host order, then the value, padded to 4 bytes
//! (`include/uapi/linux/netlink.h`); `NLA_U32` values are in host order.

use skein_common::config::NodeId;
use skein_common::regulatory::Band;

use super::*;

/// An attribute's header: length with the 4-byte header, and type.
fn header(value_len: u16, kind: u16) -> Vec<u8> {
    let len = value_len.checked_add(4).expect("a short attribute");
    [len.to_ne_bytes(), kind.to_ne_bytes()].concat()
}

fn emitted<F>(message: &Message<F>) -> Vec<u8> {
    let mut buffer = vec![0; message.buffer_len()];
    message.emit(&mut buffer);
    buffer
}

#[test]
fn a_new_radio_is_named_addressed_on_one_channel_without_an_interface_and_dies_with_the_socket() {
    let radio = Radio::new(NodeId::new(7).expect("ID"), Band::Mesh24);
    let message = new_radio(radio);
    let expected = [
        // HWSIM_ATTR_RADIO_NAME = 17: "skein-7-mesh24" and its NUL, 15 bytes, padded to 16.
        header(15, 17),
        b"skein-7-mesh24\0\0".to_vec(),
        // HWSIM_ATTR_PERM_ADDR = 22: 6 bytes, padded to 8.
        header(6, 22),
        vec![0x02, 0x73, 0x00, 0x07, 0x00, 0x24, 0, 0],
        // HWSIM_ATTR_CHANNELS = 9: 1.
        header(4, 9),
        1_u32.to_ne_bytes().to_vec(),
        // HWSIM_ATTR_NO_VIF = 18, HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE = 16: flags, no value.
        header(0, 18),
        header(0, 16),
    ]
    .concat();
    assert_eq!(emitted(&message), expected);
    // HWSIM_CMD_NEW_RADIO = 4, version 1, family MAC80211_HWSIM.
    let message = GenlMessage::from_payload(message);
    assert_eq!((message.header.cmd, message.header.version), (4, 1));
    assert_eq!(
        <Message<Hwsim> as GenlFamily>::family_name(),
        "MAC80211_HWSIM"
    );
}

#[test]
fn a_radio_moves_by_its_wiphy_index_into_the_namespace_of_a_file_descriptor() {
    let message = set_wiphy_netns(Wiphy(3), 9);
    let expected = [
        // NL80211_ATTR_WIPHY = 1, NL80211_ATTR_NETNS_FD = 219.
        header(4, 1),
        3_u32.to_ne_bytes().to_vec(),
        header(4, 219),
        9_u32.to_ne_bytes().to_vec(),
    ]
    .concat();
    assert_eq!(emitted(&message), expected);
    // NL80211_CMD_SET_WIPHY_NETNS = 49, version 1, family nl80211.
    let message = GenlMessage::from_payload(message);
    assert_eq!((message.header.cmd, message.header.version), (49, 1));
    assert_eq!(<Message<Nl80211> as GenlFamily>::family_name(), "nl80211");
}

#[test]
fn an_acknowledgement_is_the_commands_result_and_a_negative_code_is_the_kernels_refusal() {
    // `netlink_ack` (net/netlink/af_netlink.c) sends the command's return value as the code: 0
    // (no code) or hwsim's radio ID on success, a negative errno on failure.
    for (code, expected) in [
        (0, Ok(0)),
        (1, Ok(1)),
        (41, Ok(41)),
        (-17, Err(Some(17))),
        (-1, Err(Some(1))),
    ] {
        let mut ack = ErrorMessage::default();
        ack.code = std::num::NonZeroI32::new(code);
        let outcome = acknowledgement(&ack).map_err(|e| {
            let PortError::Refused(source) = e else {
                panic!("{code}: not a refusal: {e:?}");
            };
            source.raw_os_error()
        });
        assert_eq!(outcome, expected, "{code}");
    }
}

#[tokio::test]
async fn a_connection_aborted_as_asked_is_closed_and_one_that_panicked_is_a_failed_task() {
    let aborted = tokio::spawn(std::future::pending::<()>());
    aborted.abort();
    assert!(closed(aborted.await).is_ok(), "aborted");
    assert!(closed(Ok(())).is_ok(), "ended by itself");
    let panicked = tokio::spawn(async { panic!("the connection panicked") }).await;
    assert_eq!(closed(panicked).map_err(|e| e.kind()), Err("task"));
}

#[test]
fn a_reply_keeps_its_command_and_attributes() {
    let sent = set_wiphy_netns(Wiphy(3), 9);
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
            .map(|a| (a.kind(), a.value_len()))
            .collect::<Vec<_>>(),
        [(1, 4), (219, 4)]
    );
    assert_eq!(emitted(&parsed), bytes);
}
