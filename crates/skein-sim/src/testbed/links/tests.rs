// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the EUD links' rtnetlink sockets: one whose request fails early is aborted; and of a
//! link read from a dump.

use rstest::rstest;
use skein_common::testing::{if_index, node_id};
use skein_sim_model::scenario::EudLink;

use super::*;
use crate::testbed::fakes;
use crate::testbed::plan::EudVeth;

/// What `request` returns on a socket whose requests fail, and whether the task in its
/// connection's place, which runs until aborted, ended within a minute of paused time after.
async fn on_failing_socket(
    request: impl AsyncFnOnce(Socket) -> Result<(), NetlinkError>,
) -> (Result<(), NetlinkError>, bool) {
    let (connection, handle, _) = rtnetlink::new_connection().expect("an rtnetlink socket");
    // Without its connection the handle's requests fail as they are made: none reaches the
    // kernel, so no link of the machine running the test is touched.
    drop(connection);
    let (stand_in, mut ended) = fakes::until_aborted();
    let returned = request(Socket(Connection::stand_in(handle, stand_in))).await;
    (returned, ended.within_a_minute().await)
}

#[rstest]
// Each fails on its first request: `add_ip` before the address is added, `detach` before a link
// leaves its master, `clear` before a link is removed.
#[case::add_ip(async |socket: Socket, end, ip| socket.add_ip(end, ip).await)]
#[case::set_state(async |socket: Socket, end, _| socket.set_state(end).await)]
#[case::detach(async |socket: Socket, _, _| socket.detach().await)]
#[case::clear(async |socket: Socket, end, _| socket.clear(Some(end)).await)]
#[tokio::test(start_paused = true)]
async fn a_request_that_fails_early_aborts_the_connection_of_its_socket(
    #[case] request: impl AsyncFnOnce(Socket, VethEnd, Ipv4Addr) -> Result<(), NetlinkError>,
) {
    let end = EudVeth::new(node_id(1), EudLink::Attached).eud_end();
    let ip = end.ip().expect("the EUD's end has an address");
    let (returned, aborted) =
        on_failing_socket(async |socket| request(socket, end, ip).await).await;
    // The exchange failed, and rtnetlink's error after it says why: its connection is gone.
    let exchange = match &returned {
        Err(e @ NetlinkError::Exchange(_)) => std::error::Error::source(e),
        _ => None,
    };
    assert!(
        matches!(
            exchange.and_then(|source| source.downcast_ref::<rtnetlink::Error>()),
            Some(rtnetlink::Error::NetlinkProtoError(
                rtnetlink::proto::NetlinkProtoError::ConnectionClosed
            ))
        ),
        "{returned:?}"
    );
    assert!(aborted, "the connection's task is aborted");
}

#[test]
fn a_link_numbered_0_is_no_link_and_another_keeps_its_index_and_attributes() {
    assert!(Link::of(LinkMessage::default()).is_none());
    let mut message = LinkMessage::default();
    message.header.index = 3;
    message.attributes = vec![LinkAttribute::IfName("eud0".to_owned())];
    let link = Link::of(message).expect("a link numbered 3");
    assert_eq!(link.index, if_index(3));
    assert_eq!(link.attributes, [LinkAttribute::IfName("eud0".to_owned())]);
}
