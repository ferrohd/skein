// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The messages against bytes written from the kernel's headers: a netlink attribute is a 16-bit
//! length (header included) and a 16-bit type, both in host order, then the value, padded to 4 bytes
//! (`include/uapi/linux/netlink.h`); `NLA_U32` values are in host order.

use netlink_packet_core::{DoneMessage, Nla as _};
use nix::errno::Errno;
use rstest::rstest;

use super::testing::emitted;
use super::*;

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

/// A family of the codec's tests: the codec reads and writes any family's messages alike.
#[derive(Debug)]
pub(super) struct TestFamily;

impl Family for TestFamily {
    const NAME: &'static str = "test";
    const VERSION: u8 = 1;
}

/// A dump's answer `payload` as [`dumped`] reads it: the reply's command, or the refusal's errno.
fn dumped_as(
    payload: NetlinkPayload<GenlMessage<Message<TestFamily>>>,
) -> Result<Option<u8>, Errno> {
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
    NetlinkPayload::InnerMessage(GenlMessage::from_payload(Message::new(49, Vec::new()))),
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
    #[case] payload: NetlinkPayload<GenlMessage<Message<TestFamily>>>,
    #[case] expected: Result<Option<u8>, i32>,
) {
    assert_eq!(dumped_as(payload), expected.map_err(Errno::from_raw));
}

#[test]
fn a_reply_keeps_its_command_and_attributes() {
    let sent = Message::<TestFamily>::new(49, vec![u32_attr(1, 3), u32_attr(219, 7)]);
    let bytes = emitted(&sent);
    let header = GenlHeader {
        cmd: 49,
        version: 1,
    };
    let parsed = Message::<TestFamily>::parse_with_param(&bytes, header).expect("parses");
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
