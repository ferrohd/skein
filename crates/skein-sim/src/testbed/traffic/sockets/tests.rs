// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the flows' sockets that need no namespace.

use std::net::{Ipv4Addr, SocketAddr};

use super::*;

#[test]
fn a_tcp_clients_socket_is_unbound_so_connect_picks_its_port_and_address() {
    let socket = client_socket().expect("a socket");
    // An unbound IPv4 socket's name: neither address nor port yet (ADR-167).
    assert_eq!(
        socket.local_addr().expect("its name"),
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
    );
}
