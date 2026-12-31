// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of hwsim's requests against bytes written from the kernel's headers, and of the radios'
//! sockets: one per node, released on a blocking thread that their close waits for.

use std::os::fd::AsRawFd as _;
use std::path::PathBuf;
use std::pin::{Pin, pin};

use netlink_packet_generic::{GenlFamily, GenlMessage};
use skein_common::regulatory::Band;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::fakes::one_blocking_thread_held;
use crate::testbed::netlink::genl::{emitted, header};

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

#[tokio::test]
async fn each_nodes_radios_have_a_socket_of_their_own_which_their_destruction_closes() {
    let genl = Genl::new(Handle::current());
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
    let genl = Genl::new(Handle::current());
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
        let genl = Genl::new(Handle::current());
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
        let genl = Genl::new(Handle::current());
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
        let genl = Genl::new(Handle::current());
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
        let genl = Genl::new(Handle::current());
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
    let genl = Genl::new(Handle::current());
    genl.socket(node_id(1)).expect("a generic netlink socket");
    let socket = socket_of(&genl, node_id(1));
    drop(genl);
    // The drop only schedules the connection's abort: its task goes once the runtime runs.
    tokio::task::yield_now().await;
    assert_eq!(descriptors_of(&socket), 0, "{} released", socket.display());
}
