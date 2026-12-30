// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The messages against bytes written from the kernel's headers: a netlink attribute is a 16-bit
//! length (header included) and a 16-bit type, both in host order, then the value, padded to 4 bytes
//! (`include/uapi/linux/netlink.h`); `NLA_U32` values are in host order.

use std::os::fd::AsRawFd as _;
use std::path::PathBuf;
use std::pin::{Pin, pin};

use netlink_packet_core::{DoneMessage, Nla as _};
use rstest::rstest;
use skein_common::regulatory::Band;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::fakes::one_blocking_thread_held;

/// An attribute's header: length with the 4-byte header, and type.
fn header(value_len: u16, kind: u16) -> Vec<u8> {
    let len = value_len.checked_add(4).expect("a short attribute");
    [len.to_ne_bytes(), kind.to_ne_bytes()].concat()
}

fn emitted<F>(message: &Message<F>) -> Vec<u8> {
    let mut buffer = Vec::new();
    message.emit(&mut buffer).expect("emitted");
    buffer
}

#[test]
fn a_new_radio_is_named_addressed_on_one_channel_without_an_interface_and_dies_with_the_socket() {
    let radio = Radio::new(node_id(7), Band::Mesh24);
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
        let PortError::Refused(source) = e else {
            panic!("not a refusal: {e:?}");
        };
        source.raw_os_error()
    });
    assert_eq!(outcome, expected);
}

/// A dump's answer `payload` as [`dumped`] reads it: the reply's command, or the refusal's errno.
fn dumped_as(payload: NetlinkPayload<GenlMessage<Message<Nl80211>>>) -> Result<Option<u8>, i32> {
    dumped(payload)
        .map(|reply| reply.map(|reply| reply.command()))
        .map_err(|e| {
            let PortError::Refused(source) = e else {
                panic!("not a refusal: {e:?}");
            };
            source.raw_os_error().expect("an errno")
        })
}

#[rstest]
#[case::a_reply(
    NetlinkPayload::InnerMessage(GenlMessage::from_payload(set_wiphy_netns(Wiphy(3), 9))),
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
    assert_eq!(dumped_as(payload), expected);
}

#[tokio::test]
async fn each_nodes_radios_have_a_socket_of_their_own_which_their_destruction_closes() {
    let genl = Genl::default();
    let opened = |genl: &Genl| genl.sockets().keys().copied().collect::<Vec<_>>();
    assert_eq!(
        opened(&genl),
        [],
        "a socket opens with its node's first radio"
    );
    for n in [4, 1, 4] {
        genl.socket(node_id(n)).expect("a generic netlink socket");
    }
    assert_eq!(opened(&genl), [node_id(1), node_id(4)]);
    genl.destroy(node_id(1)).await.expect("closed");
    assert_eq!(opened(&genl), [node_id(4)], "another node's radios stay");
    genl.destroy(node_id(1))
        .await
        .expect("nothing left to close");
    genl.destroy_all().await.expect("every socket closed");
}

/// What `/proc/self/fd` links each descriptor of `node`'s socket to: `socket:[<inode>]`.
#[track_caller]
fn socket_of(genl: &Genl, node: NodeId) -> PathBuf {
    let fd = genl.sockets()[&node].last.as_raw_fd();
    std::fs::read_link(format!("/proc/self/fd/{fd}")).expect("the socket's inode")
}

/// How many of the process's descriptors are of `socket`, as [`socket_of`] names it.
#[track_caller]
fn descriptors_of(socket: &Path) -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("the process's descriptors")
        .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
        .filter(|target| target == socket)
        .count()
}

#[tokio::test]
async fn a_destroyed_nodes_socket_has_no_descriptor_left_once_destroy_returns() {
    let genl = Genl::default();
    genl.socket(node_id(1)).expect("a generic netlink socket");
    let socket = socket_of(&genl, node_id(1));
    assert_eq!(descriptors_of(&socket), 2, "the connection's, and the last");
    genl.destroy(node_id(1)).await.expect("closed");
    assert_eq!(descriptors_of(&socket), 0, "{} released", socket.display());
}

/// Lets the runtime run its other tasks once, with `closing` polled.
///
/// # Panics
/// If `closing` returns.
async fn a_turn_without(closing: Pin<&mut impl Future<Output = Result<(), PortError>>>) {
    tokio::select! {
        closed = closing => panic!("returned with the blocking thread held: {closed:?}"),
        () = tokio::task::yield_now() => {}
    }
}

#[test]
fn a_destroyed_nodes_socket_is_released_on_a_blocking_thread_which_destroy_waits_for() {
    let (runtime, hold) = one_blocking_thread_held();
    runtime.block_on(async move {
        let genl = Genl::default();
        genl.socket(node_id(1)).expect("a generic netlink socket");
        let socket = socket_of(&genl, node_id(1));
        let mut destroy = pin!(genl.destroy(node_id(1)));
        // The connection's task goes in a turn or two, and its descriptor with it; the release
        // waits for the blocking thread, and `destroy` for the release, however long this runs.
        for _ in 0..10 {
            a_turn_without(destroy.as_mut()).await;
        }
        assert_eq!(
            descriptors_of(&socket),
            1,
            "the last, kept for the blocking thread"
        );
        drop(hold);
        destroy.await.expect("closed");
        assert_eq!(descriptors_of(&socket), 0, "{} released", socket.display());
    });
}

#[test]
fn the_last_descriptor_goes_to_the_blocking_thread_only_once_the_connection_is_gone() {
    let (runtime, hold) = one_blocking_thread_held();
    runtime.block_on(async move {
        let genl = Genl::default();
        genl.socket(node_id(1)).expect("a generic netlink socket");
        let socket = socket_of(&genl, node_id(1));
        let mut destroy = pin!(genl.destroy(node_id(1)));
        // Polled once, the runtime given no turn: the connection is aborted, not yet gone.
        tokio::select! {
            biased;
            destroyed = destroy.as_mut() => panic!("destroy returned at once: {destroyed:?}"),
            () = std::future::ready(()) => {}
        }
        // The one blocking thread runs its queue in order: whatever `destroy` queued, then this.
        let (done, ran) = std::sync::mpsc::channel::<()>();
        drop(tokio::task::spawn_blocking(move || done.send(())));
        drop(hold);
        ran.recv().expect("the blocking queue ran");
        assert_eq!(
            descriptors_of(&socket),
            2,
            "nothing closed before the connection is gone"
        );
        destroy.await.expect("closed");
        assert_eq!(descriptors_of(&socket), 0, "{} released", socket.display());
    });
}

#[test]
fn a_release_whose_destroy_is_dropped_is_waited_for_by_destroy_all() {
    let (runtime, hold) = one_blocking_thread_held();
    runtime.block_on(async move {
        let genl = Genl::default();
        genl.socket(node_id(1)).expect("a generic netlink socket");
        let socket = socket_of(&genl, node_id(1));
        let mut destroy = Box::pin(genl.destroy(node_id(1)));
        for _ in 0..10 {
            a_turn_without(destroy.as_mut()).await;
        }
        assert_eq!(descriptors_of(&socket), 1, "the release queued");
        // As a clear is when the play ends during it.
        drop(destroy);
        let mut destroy_all = pin!(genl.destroy_all());
        for _ in 0..10 {
            a_turn_without(destroy_all.as_mut()).await;
        }
        assert_eq!(
            descriptors_of(&socket),
            1,
            "the last, kept for the blocking thread"
        );
        drop(hold);
        destroy_all.await.expect("every socket closed");
        assert_eq!(descriptors_of(&socket), 0, "{} released", socket.display());
    });
}

#[test]
fn destroy_all_closes_every_nodes_socket_at_once() {
    let (runtime, hold) = one_blocking_thread_held();
    runtime.block_on(async move {
        let genl = Genl::default();
        let nodes = [node_id(1), node_id(4)];
        for node in nodes {
            genl.socket(node).expect("a generic netlink socket");
        }
        let sockets = nodes.map(|node| socket_of(&genl, node));
        let mut destroy_all = pin!(genl.destroy_all());
        // Every connection goes, and every release waits for the blocking thread: one after the
        // other, the second socket would keep both its descriptors until the first is released.
        for _ in 0..10 {
            a_turn_without(destroy_all.as_mut()).await;
        }
        for socket in &sockets {
            assert_eq!(
                descriptors_of(socket),
                1,
                "{}: its close under way, the last kept for the blocking thread",
                socket.display()
            );
        }
        drop(hold);
        destroy_all.await.expect("every socket closed");
        for socket in &sockets {
            assert_eq!(descriptors_of(socket), 0, "{} released", socket.display());
        }
    });
}

#[tokio::test]
async fn a_socket_dropped_without_its_close_is_released_once_its_connection_is_gone() {
    let genl = Genl::default();
    genl.socket(node_id(1)).expect("a generic netlink socket");
    let socket = socket_of(&genl, node_id(1));
    drop(genl);
    // The drop only schedules the connection's abort: its task goes once the runtime runs.
    tokio::task::yield_now().await;
    assert_eq!(descriptors_of(&socket), 0, "{} released", socket.display());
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
    #[case::listed_in_the_first_message(2412, Some(20))]
    #[case::listed_in_the_second_message(2472, Some(20))]
    #[case::on_5_ghz(5500, Some(27))]
    // 27.5 dBm: the card allows no more than 27.
    #[case::at_27_5_dbm(5660, Some(27))]
    // Disabled, without a power, or not listed: nothing.
    #[case::disabled(2484, None)]
    #[case::without_a_power(5700, None)]
    #[case::not_listed(5180, None)]
    fn a_channels_power_is_found_in_whichever_message_lists_it_in_whole_dbm_rounded_down(
        #[case] mhz: u32,
        #[case] expected: Option<u8>,
    ) {
        assert_eq!(
            card_max(&dump(), Khz::from_mhz(mhz)).map(TxLevel::dbm),
            expected
        );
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
        assert_eq!(card_max(&dump, Khz::from_mhz(2412)), None);
        assert_eq!(
            card_max(&dump, Khz::from_khz(2_412_500)).map(TxLevel::dbm),
            Some(10)
        );
        assert_eq!(
            card_max(&dump, Khz::from_mhz(2417)).map(TxLevel::dbm),
            Some(255)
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
