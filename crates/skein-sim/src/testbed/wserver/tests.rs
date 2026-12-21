// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the wserver protocol: the bytes on the wire, the replies, and a connection to a fake
//! server on a socket of its own.

use tokio::net::UnixListener;

use super::*;

fn mac(text: &str) -> MacAddress {
    text.parse().expect("a MAC address")
}

fn update(snr: i32) -> SnrUpdate {
    SnrUpdate {
        from: mac("02:73:00:01:00:24"),
        to: mac("02:73:00:04:00:24"),
        snr: Snr::from_db(snr),
    }
}

fn reply(request: &[u8; REQUEST_LEN], result: u8) -> [u8; REPLY_LEN] {
    let mut reply = [0_u8; REPLY_LEN];
    reply[0] = ONE_WAY_SNR_UPDATE_RESPONSE;
    reply[1..=REQUEST_LEN].copy_from_slice(request);
    reply[REPLY_LEN - 1] = result;
    reply
}

#[test]
fn a_request_is_the_type_the_two_addresses_and_the_snr_in_network_order() {
    // As nix/tests/vm/wserver.py packs it ("!B6s6si"), which the VM test wmediumd checks against
    // the fork: 25, the sender, the receiver, a signed 32-bit SNR, big-endian.
    let expected = |snr: [u8; 4]| {
        let mut bytes = vec![
            25, 0x02, 0x73, 0x00, 0x01, 0x00, 0x24, 0x02, 0x73, 0x00, 0x04, 0x00, 0x24,
        ];
        bytes.extend(snr);
        bytes
    };
    assert_eq!(update(17).request().to_vec(), expected([0, 0, 0, 17]));
    assert_eq!(
        update(-10).request().to_vec(),
        expected([0xff, 0xff, 0xff, 0xf6])
    );
}

#[test]
fn a_reply_says_whether_wmediumd_took_its_request() {
    let request = update(17).request();
    assert!(check_reply(&request, &reply(&request, 0)).is_ok());
    for (result, kind) in [
        (1, "wserver-station-not-found"),
        (3, "wserver-wrong-mode"),
        (2, "wserver-result"),
        (9, "wserver-result"),
    ] {
        let error = check_reply(&request, &reply(&request, result)).expect_err("refused");
        assert_eq!(error.kind(), kind, "result {result}");
    }
    // The reply to SNR_UPDATE, or to another link's update, does not answer this one.
    let mut both_ways = reply(&request, 0);
    both_ways[0] = 2;
    let other = reply(&update(18).request(), 0);
    for wrong in [both_ways, other] {
        assert_eq!(
            check_reply(&request, &wrong).map_err(|e| e.kind()),
            Err("wserver-mismatch")
        );
    }
}

/// A wserver that answers every request with `result`, and closes after `answers` of them.
fn server(
    socket: &Path,
    result: u8,
    answers: usize,
) -> tokio::task::JoinHandle<Vec<[u8; REQUEST_LEN]>> {
    let listener = UnixListener::bind(socket).expect("a socket");
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("a client");
        let mut seen = Vec::new();
        for _ in 0..answers {
            let mut request = [0_u8; REQUEST_LEN];
            if stream.read_exact(&mut request).await.is_err() {
                break;
            }
            stream
                .write_all(&reply(&request, result))
                .await
                .expect("a reply");
            seen.push(request);
        }
        seen
    })
}

#[tokio::test]
async fn updates_go_one_after_the_other_each_answered() {
    let dir = tempfile::tempdir().expect("a directory");
    let socket = dir.path().join("wmediumd.sock");
    let served = server(&socket, 0, 3);
    let mut wserver = Wserver::connect(&socket).await.expect("connected");
    let updates = [update(17), update(-4), update(30)];
    wserver.send(&updates).await.expect("taken");
    drop(wserver);
    let seen = served.await.expect("the server");
    assert_eq!(seen, updates.map(|u| u.request()));
}

#[tokio::test]
async fn the_first_update_refused_stops_the_rest() {
    let dir = tempfile::tempdir().expect("a directory");
    let socket = dir.path().join("wmediumd.sock");
    let served = server(&socket, 1, 3);
    let mut wserver = Wserver::connect(&socket).await.expect("connected");
    let error = wserver
        .send(&[update(17), update(18)])
        .await
        .expect_err("refused");
    assert_eq!(error.kind(), "wserver-station-not-found");
    drop(wserver);
    assert_eq!(served.await.expect("the server").len(), 1);
}

#[tokio::test]
async fn a_connection_wmediumd_closes_fails_and_names_its_socket() {
    let dir = tempfile::tempdir().expect("a directory");
    let socket = dir.path().join("wmediumd.sock");
    let _served = server(&socket, 0, 0);
    let mut wserver = Wserver::connect(&socket).await.expect("connected");
    let error = wserver.send(&[update(17)]).await.expect_err("closed");
    assert_eq!(error.kind(), "wserver-io");
    assert!(error.to_string().ends_with("wmediumd.sock"), "{error}");
    let missing = Wserver::connect(&dir.path().join("none.sock"))
        .await
        .expect_err("no socket");
    assert_eq!(missing.kind(), "wserver-io");
}
