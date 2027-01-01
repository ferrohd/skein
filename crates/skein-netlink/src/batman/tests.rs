// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of batman-adv's replies: the kernel's own, recorded, and made-up ones for what it does not
//! send every run.

use netlink_packet_core::{DecodeError, DefaultNla, DoneMessage, NetlinkPayload, Nla as _};
use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::{assert_text_forms, if_index, mac};

use super::*;
use crate::NetlinkError;
use crate::genl::{ReplyErrorKind, dumped};
use crate::testing::{changed, recorded, recorded_bytes, reply_of};

/// Node 1's originators dump in the VM test `sim-events` (2026-12-22, batman-adv 2026.4, captured
/// with nlmon in its namespace at about t = 139 s): node 4 through its `mesh5`, then the best route,
/// through its `mesh24`.
const ORIGINATORS: [&str; 2] = [
    "08010000 0a000900 02730004 00240000 0a001800 02730004 00050000 0a000700 6d657368 35000000 \
     08000600 04000000 08001a00 644b0000 08001700 5a010000",
    "08010000 0a000900 02730004 00240000 0a001800 02730004 00240000 0b000700 6d657368 32340000 \
     08000600 03000000 08001a00 b4aa0000 08001700 5a010000 04001600",
];

/// Node 1's neighbours dump of the same second: node 4 on `mesh24`, and on `mesh5`, silent since
/// the radar moved node 4's `mesh5` away at 105 s.
const NEIGHBOURS: [&str; 2] = [
    "09010000 0a001800 02730004 00240000 0b000700 6d657368 32340000 08000600 03000000 08001700 \
     73000000 08001a00 b4aa0000",
    "09010000 0a001800 02730004 00050000 0a000700 6d657368 35000000 08000600 04000000 08001700 \
     c36a0000 08001a00 00000000",
];

/// Node 4's local translations dump in a sim-traffic run (2026-12-24, batman-adv 2026.4,
/// captured with nlmon in its namespace at about t = 33 s, once its EUD had announced itself,
/// ADR-132): its EUD, then its bridge's own address, untagged and on VLAN 1.
const LOCAL_TRANSLATIONS: [&str; 3] = [
    "06010000 0a001000 02730004 000f0000 08001300 27bf78ac 06001400 00000000 08001500 00000000 \
     08001700 de030000",
    "06010000 0a001000 02730004 00010000 08001300 27bf78ac 06001400 00000000 08001500 00010000",
    "06010000 0a001000 02730004 00010000 08001300 c8f185b3 06001400 01800000 08001500 00010000",
];

#[test]
fn the_kernels_local_translations_dump_gives_each_client_of_each_vlan() {
    let replies: Vec<Message<Batadv>> =
        LOCAL_TRANSLATIONS.iter().map(|hex| recorded(hex)).collect();
    let clients = local_clients(&replies).expect("clients");
    assert_eq!(
        clients,
        [
            mac("02:73:00:04:00:0f"),
            mac("02:73:00:04:00:01"),
            mac("02:73:00:04:00:01"),
        ]
    );
}

/// The recorded translation of node 4's EUD.
fn eud_translation() -> Message<Batadv> {
    recorded(LOCAL_TRANSLATIONS[0])
}

/// [`eud_translation`]'s attributes but its address.
fn without_address() -> Vec<DefaultNla> {
    eud_translation()
        .attributes()
        .iter()
        .filter(|a| a.kind() != BATADV_ATTR_TT_ADDRESS.number())
        .cloned()
        .collect()
}

#[rstest]
#[case::no_address(Message::from_parts(BATADV_CMD_GET_TRANSTABLE_LOCAL.number(), without_address()))]
#[case::an_originators_entry(Message::from_parts(
    BATADV_CMD_GET_ORIGINATORS.number(),
    eud_translation().attributes().to_vec()
))]
fn a_local_translation_without_its_address_or_of_another_dump_is_refused(
    #[case] reply: Message<Batadv>,
) {
    let refused = local_clients(&[reply]).expect_err("refused");
    assert_eq!(refused.kind(), BatmanErrorKind::Reply, "{refused:?}");
}

#[test]
fn the_kernels_originators_dump_gives_the_best_route_to_each_originator() {
    let replies: Vec<Message<Batadv>> = ORIGINATORS.iter().map(|hex| recorded(hex)).collect();
    let routes = best_routes(&replies).expect("routes");
    assert_eq!(
        routes,
        [Route {
            originator: mac("02:73:00:04:00:24"),
            next_hop: mac("02:73:00:04:00:24"),
            band: Band::Mesh24,
            // 43.7 Mb/s: batman's 437 hundreds of kbit/s, times 100.
            throughput: Throughput::from_kbps(43_700),
            last_seen: Duration::from_millis(346),
        }]
    );
}

#[test]
fn the_kernels_neighbours_dump_gives_every_neighbour_with_its_band() {
    let replies: Vec<Message<Batadv>> = NEIGHBOURS.iter().map(|hex| recorded(hex)).collect();
    let neighbours = neighbours_of(&replies).expect("neighbours");
    assert_eq!(
        neighbours,
        [
            Neighbour {
                address: mac("02:73:00:04:00:24"),
                band: Band::Mesh24,
                throughput: Throughput::from_kbps(43_700),
                last_seen: Duration::from_millis(115),
            },
            Neighbour {
                address: mac("02:73:00:04:00:05"),
                band: Band::Mesh5,
                throughput: Throughput::from_kbps(0),
                last_seen: Duration::from_millis(27_331),
            },
        ]
    );
}

#[rstest]
#[case::originators(Originators::of(if_index(7)).request(), BATADV_CMD_GET_ORIGINATORS)]
#[case::neighbours(Neighbours::of(if_index(7)).request(), BATADV_CMD_GET_NEIGHBORS)]
#[case::local_translations(
    LocalTranslations::of(if_index(7)).request(),
    BATADV_CMD_GET_TRANSTABLE_LOCAL
)]
fn the_requests_ask_for_one_mesh_interface(
    #[case] request: Message<Batadv>,
    #[case] command: Command<Batadv>,
) {
    assert_eq!(request.command(), command.number());
    // BATADV_ATTR_MESH_IFINDEX = 3, a u32 in host order.
    assert_eq!(
        request.attributes(),
        [DefaultNla::new(3, 7_u32.to_ne_bytes().to_vec())]
    );
}

#[rstest]
// Each a dump's end as `netlink_dump_done` puts it, the error its dump callback returned, negated.
#[case::no_active_primary_interface(nix::libc::ENOENT, true)]
#[case::no_such_mesh_interface(nix::libc::ENODEV, false)]
#[case::not_permitted(nix::libc::EPERM, false)]
#[case::interrupted(nix::libc::EINTR, false)]
fn only_a_dump_ended_with_enoent_says_the_mesh_interface_has_no_active_interface(
    #[case] errno: i32,
    #[case] inactive: bool,
) {
    let code = errno.checked_neg().expect("an errno");
    let end = NetlinkPayload::Done(DoneMessage::new(code));
    let read = dumped::<Batadv>(end);
    assert!(
        matches!(read, Err(NetlinkError::Refused(refused)) if refused == Errno::from_raw(errno)),
        "{read:?}"
    );
    assert_eq!(
        matches!(read, Err(NetlinkError::Refused(INACTIVE))),
        inactive
    );
}

/// The recorded best route with the attribute `kind`'s value replaced by `value`, as it is, or the
/// attribute left out.
fn best_with(kind: AttributeType<Batadv>, value: Option<Vec<u8>>) -> Message<Batadv> {
    let reply: Message<Batadv> = recorded(ORIGINATORS[1]);
    let mut attributes: Vec<DefaultNla> = reply
        .attributes()
        .iter()
        .filter(|a| a.kind() != kind.number())
        .cloned()
        .collect();
    attributes.extend(value.map(|value| DefaultNla::new(kind.number(), value)));
    Message::from_parts(BATADV_CMD_GET_ORIGINATORS.number(), attributes)
}

#[rstest]
#[case::a_neighbours_entry_in_an_originators_dump(
    Message::from_parts(
        BATADV_CMD_GET_NEIGHBORS.number(),
        recorded::<Batadv>(NEIGHBOURS[0]).attributes().to_vec()
    ),
    BatmanErrorKind::Reply,
    Some(ReplyErrorKind::Command)
)]
#[case::no_throughput(
    best_with(BATADV_ATTR_THROUGHPUT, None),
    BatmanErrorKind::Reply,
    Some(ReplyErrorKind::Missing)
)]
#[case::no_next_hop(
    best_with(BATADV_ATTR_NEIGH_ADDRESS, None),
    BatmanErrorKind::Reply,
    Some(ReplyErrorKind::Missing)
)]
#[case::a_five_byte_address(
    best_with(BATADV_ATTR_ORIG_ADDRESS, Some(vec![2, 0x73, 0, 4, 0])),
    BatmanErrorKind::Reply,
    Some(ReplyErrorKind::Malformed)
)]
#[case::a_two_byte_throughput(
    best_with(BATADV_ATTR_THROUGHPUT, Some(vec![1, 2])),
    BatmanErrorKind::Reply,
    Some(ReplyErrorKind::Malformed)
)]
#[case::an_interface_that_is_not_a_bands(
    best_with(BATADV_ATTR_HARD_IFNAME, Some(b"eth0\0".to_vec())),
    BatmanErrorKind::Interface,
    None
)]
fn a_reply_that_is_not_what_was_asked_is_refused_with_its_kind_and_the_replys(
    #[case] reply: Message<Batadv>,
    #[case] kind: BatmanErrorKind,
    #[case] reply_kind: Option<ReplyErrorKind>,
) {
    let refused = best_routes(&[reply]).expect_err("refused");
    let of_the_reply = match &refused {
        BatmanError::Reply(reply) => Some(reply.kind()),
        BatmanError::Interface(_) => None,
    };
    assert_eq!(
        (refused.kind(), of_the_reply),
        (kind, reply_kind),
        "{refused:?}"
    );
}

#[test]
fn the_kinds_of_batman_errors_print_as_their_labels_and_parse_back() {
    assert_text_forms::<BatmanErrorKind>(&["batman-reply", "batman-interface-unknown"]);
}

#[test]
fn a_refusal_names_the_command_and_the_attribute() {
    let refused = best_routes(&[best_with(BATADV_ATTR_THROUGHPUT, None)]).expect_err("refused");
    let BatmanError::Reply(reply) = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(reply.kind(), ReplyErrorKind::Missing);
    assert_eq!(
        reply.to_string(),
        "BATADV_CMD_GET_ORIGINATORS's reply lacks BATADV_ATTR_THROUGHPUT"
    );
    let short = best_with(BATADV_ATTR_THROUGHPUT, Some(vec![1, 2]));
    let refused = best_routes(&[short]).expect_err("refused");
    assert_eq!(
        std::error::Error::source(&refused).map(ToString::to_string),
        Some(
            "BATADV_CMD_GET_ORIGINATORS's BATADV_ATTR_THROUGHPUT is malformed (2 bytes)".to_owned()
        )
    );
}

#[rstest]
// netlink-packet-core 1.0.0 puts its error's kind before the number and MAC texts 0.9 had. The
// reason a value that is not UTF-8 is refused is compared by its type alone: its text ends with
// std's `FromUtf8Error`, whose wording std does not promise, and 1.0 words its own part differently
// ("invalid UTF-8 sequence").
#[case::a_two_byte_throughput(
    BATADV_ATTR_THROUGHPUT,
    vec![1, 2],
    "BATADV_CMD_GET_ORIGINATORS's BATADV_ATTR_THROUGHPUT is malformed (2 bytes)",
    Some("invalid value: Invalid number. Expected 4 bytes, received 2 bytes")
)]
#[case::a_five_byte_address(
    BATADV_ATTR_ORIG_ADDRESS,
    vec![2, 0x73, 0, 4, 0],
    "BATADV_CMD_GET_ORIGINATORS's BATADV_ATTR_ORIG_ADDRESS is malformed (5 bytes)",
    Some("invalid value: Invalid MAC address. Expected 6 bytes, received 5 bytes")
)]
#[case::an_interface_name_that_is_not_utf_8(
    BATADV_ATTR_HARD_IFNAME,
    vec![0xff, 0],
    "BATADV_CMD_GET_ORIGINATORS's BATADV_ATTR_HARD_IFNAME is malformed (2 bytes)",
    None
)]
fn a_malformed_attribute_keeps_the_reason_netlink_packet_cores_parser_gave(
    #[case] kind: AttributeType<Batadv>,
    #[case] value: Vec<u8>,
    #[case] malformed: &str,
    #[case] reason: Option<&str>,
) {
    let refused = best_routes(&[best_with(kind, Some(value))]).expect_err("refused");
    let causes = std::iter::successors(std::error::Error::source(&refused), |e| e.source())
        .collect::<Vec<_>>();
    let [malformed_error, reason_error] = causes.as_slice() else {
        panic!("{causes:?}");
    };
    assert_eq!(malformed_error.to_string(), malformed);
    assert!(reason_error.is::<DecodeError>(), "{reason_error:?}");
    if let Some(reason) = reason {
        assert_eq!(reason_error.to_string(), reason);
    }
}

/// The replies of a dump of `command`, each of `bytes` that are attributes.
fn replies_of(command: Command<Batadv>, bytes: &[Vec<u8>]) -> Vec<Message<Batadv>> {
    bytes
        .iter()
        .filter_map(|bytes| reply_of(command, bytes))
        .collect()
}

/// What every dump read holds, whatever it was read from: at most a route an entry, a neighbour
/// each, and a client each.
fn refused_or_read(
    originators: &[Message<Batadv>],
    neighbours: &[Message<Batadv>],
    translations: &[Message<Batadv>],
) -> Result<(), TestCaseError> {
    if let Ok(routes) = best_routes(originators) {
        prop_assert!(routes.len() <= originators.len());
    }
    if let Ok(read) = neighbours_of(neighbours) {
        prop_assert_eq!(read.len(), neighbours.len());
    }
    if let Ok(clients) = local_clients(translations) {
        prop_assert_eq!(clients.len(), translations.len());
    }
    Ok(())
}

/// An entry of `command` with the attributes batman-adv puts, each of any length, and its hard
/// interface named any of a few names.
fn entries(command: Command<Batadv>) -> impl Strategy<Value = Message<Batadv>> {
    let attribute = prop_oneof![
        (
            prop::sample::select(vec![
                BATADV_ATTR_ORIG_ADDRESS,
                BATADV_ATTR_NEIGH_ADDRESS,
                BATADV_ATTR_THROUGHPUT,
                BATADV_ATTR_LAST_SEEN_MSECS,
                BATADV_ATTR_FLAG_BEST,
                BATADV_ATTR_HARD_IFNAME,
                BATADV_ATTR_TT_ADDRESS,
            ]),
            prop::collection::vec(any::<u8>(), 0..10),
        )
            .prop_map(|(kind, value)| Attribute::of(kind, value)),
        prop::sample::select(vec!["mesh24", "mesh5", "eth0", ""])
            .prop_map(|name| Attribute::text(BATADV_ATTR_HARD_IFNAME, name)),
    ];
    prop::collection::vec(attribute, 0..10)
        .prop_map(move |attributes| Message::new(command, attributes))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn any_bytes_are_no_attributes_or_an_entry_refused_or_read(
        bytes in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..128), 1..4),
    ) {
        refused_or_read(
            &replies_of(BATADV_CMD_GET_ORIGINATORS, &bytes),
            &replies_of(BATADV_CMD_GET_NEIGHBORS, &bytes),
            &replies_of(BATADV_CMD_GET_TRANSTABLE_LOCAL, &bytes),
        )?;
    }

    #[test]
    fn the_kernels_entries_changed_are_no_attributes_or_refused_or_read(
        originator in changed(recorded_bytes(ORIGINATORS[1])[4..].to_vec()),
        neighbour in changed(recorded_bytes(NEIGHBOURS[0])[4..].to_vec()),
        translation in changed(recorded_bytes(LOCAL_TRANSLATIONS[0])[4..].to_vec()),
    ) {
        refused_or_read(
            &replies_of(BATADV_CMD_GET_ORIGINATORS, &[originator]),
            &replies_of(BATADV_CMD_GET_NEIGHBORS, &[neighbour]),
            &replies_of(BATADV_CMD_GET_TRANSTABLE_LOCAL, &[translation]),
        )?;
    }

    #[test]
    fn entries_with_any_attributes_of_any_length_are_refused_or_read(
        originators in prop::collection::vec(entries(BATADV_CMD_GET_ORIGINATORS), 0..3),
        neighbours in prop::collection::vec(entries(BATADV_CMD_GET_NEIGHBORS), 0..3),
        translations in prop::collection::vec(entries(BATADV_CMD_GET_TRANSTABLE_LOCAL), 0..3),
    ) {
        refused_or_read(&originators, &neighbours, &translations)?;
    }
}
