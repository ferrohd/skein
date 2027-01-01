// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the wserver protocol: the bytes on the wire, the replies, and a connection to a fake
//! server on a socket of its own.

use rstest::rstest;
use skein_common::testing::mac;
use tokio::net::UnixListener;

use super::*;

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

fn gray_update(unicast_data: UnicastData) -> GrayUpdate {
    GrayUpdate {
        from: mac("02:73:00:01:00:24"),
        to: mac("02:73:00:04:00:24"),
        unicast_data,
    }
}

fn gray_reply(request: &[u8; GRAY_REQUEST_LEN], result: u8) -> [u8; GRAY_REPLY_LEN] {
    let mut reply = [0_u8; GRAY_REPLY_LEN];
    reply[0] = ONE_WAY_GRAY_UPDATE_RESPONSE;
    reply[1..=GRAY_REQUEST_LEN].copy_from_slice(request);
    reply[GRAY_REPLY_LEN - 1] = result;
    reply
}

#[rstest]
#[case::gray(UnicastData::Lost, 1)]
#[case::not_gray(UnicastData::Carried, 0)]
fn a_gray_request_is_the_type_the_two_addresses_and_a_byte(
    #[case] unicast_data: UnicastData,
    #[case] byte: u8,
) {
    // As nix/tests/vm/lib/wserver.py packs it ("!B6s6sB"), which the VM test wmediumd checks against
    // patch 0011: 27, the sender, the receiver, 1 gray or 0 not.
    assert_eq!(
        gray_update(unicast_data).request().to_vec(),
        [
            27, 0x02, 0x73, 0x00, 0x01, 0x00, 0x24, 0x02, 0x73, 0x00, 0x04, 0x00, 0x24, byte
        ]
    );
}

#[rstest]
#[case::success(0, None)]
#[case::station_not_found(1, Some("wserver-station-not-found"))]
#[case::no_known_result(9, Some("wserver-result"))]
fn a_gray_reply_says_whether_wmediumd_took_its_request(
    #[case] result: u8,
    #[case] kind: Option<&str>,
) {
    let request = gray_update(UnicastData::Lost).request();
    assert_eq!(
        check_gray_reply(&request, &gray_reply(&request, result)).map_err(|e| e.kind()),
        kind.map_or(Ok(()), Err)
    );
}

#[rstest]
// The reply to an SNR update, or to the other flag's, does not answer this one.
#[case::the_reply_type_of_an_snr_update({
    let mut snr = gray_reply(&gray_update(UnicastData::Lost).request(), 0);
    snr[0] = ONE_WAY_SNR_UPDATE_RESPONSE;
    snr
})]
#[case::the_reply_to_the_other_flag(gray_reply(&gray_update(UnicastData::Carried).request(), 0))]
fn a_gray_reply_to_another_request_does_not_answer_it(#[case] wrong: [u8; GRAY_REPLY_LEN]) {
    let request = gray_update(UnicastData::Lost).request();
    assert_eq!(
        check_gray_reply(&request, &wrong).map_err(|e| e.kind()),
        Err("wserver-mismatch")
    );
}

#[test]
fn a_request_is_the_type_the_two_addresses_and_the_snr_in_network_order() {
    // As nix/tests/vm/lib/wserver.py packs it ("!B6s6si"), which the VM test wmediumd checks against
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
fn a_reply_of_success_says_wmediumd_took_its_request() {
    let request = update(17).request();
    assert!(check_reply(&request, &reply(&request, 0)).is_ok());
}

#[rstest]
#[case::station_not_found(1, "wserver-station-not-found")]
#[case::wrong_mode(3, "wserver-wrong-mode")]
#[case::interface_duplicate(2, "wserver-result")]
#[case::no_known_result(9, "wserver-result")]
fn a_reply_says_whether_wmediumd_took_its_request(#[case] result: u8, #[case] kind: &str) {
    let request = update(17).request();
    let error = check_reply(&request, &reply(&request, result)).expect_err("refused");
    assert_eq!(error.kind(), kind);
}

#[rstest]
// The reply to SNR_UPDATE, or to another link's update, does not answer this one.
#[case::the_reply_to_snr_update({
    let mut both_ways = reply(&update(17).request(), 0);
    both_ways[0] = 2;
    both_ways
})]
#[case::the_reply_to_another_links_update(reply(&update(18).request(), 0))]
fn a_reply_to_another_request_does_not_answer_it(#[case] wrong: [u8; REPLY_LEN]) {
    let request = update(17).request();
    assert_eq!(
        check_reply(&request, &wrong).map_err(|e| e.kind()),
        Err("wserver-mismatch")
    );
}

/// A wserver that answers every request, an SNR or a gray update, with `result`, and closes after
/// `answers` of them; it returns each request it read.
fn server(socket: &Path, result: u8, answers: usize) -> tokio::task::JoinHandle<Vec<Vec<u8>>> {
    let listener = UnixListener::bind(socket).expect("a socket");
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("a client");
        let mut seen = Vec::new();
        for _ in 0..answers {
            let mut kind = [0_u8; 1];
            if stream.read_exact(&mut kind).await.is_err() {
                break;
            }
            let answer = if kind[0] == ONE_WAY_GRAY_UPDATE_REQUEST {
                let mut request = [0_u8; GRAY_REQUEST_LEN];
                request[0] = kind[0];
                stream
                    .read_exact(&mut request[1..])
                    .await
                    .expect("a request");
                seen.push(request.to_vec());
                gray_reply(&request, result).to_vec()
            } else {
                let mut request = [0_u8; REQUEST_LEN];
                request[0] = kind[0];
                stream
                    .read_exact(&mut request[1..])
                    .await
                    .expect("a request");
                seen.push(request.to_vec());
                reply(&request, result).to_vec()
            };
            stream.write_all(&answer).await.expect("a reply");
        }
        seen
    })
}

#[tokio::test]
async fn updates_of_either_kind_go_one_after_the_other_each_answered() {
    let dir = tempfile::tempdir().expect("a directory");
    let socket = dir.path().join("wmediumd.sock");
    let served = server(&socket, 0, 4);
    let mut wserver = Wserver::connect(&socket).await.expect("connected");
    let gray = gray_update(UnicastData::Lost);
    let updates = [
        LinkUpdate::Snr(update(17)),
        LinkUpdate::Gray(gray),
        LinkUpdate::Snr(update(-4)),
        LinkUpdate::Snr(update(30)),
    ];
    wserver.send(&updates).await.expect("taken");
    drop(wserver);
    let seen = served.await.expect("the server");
    assert_eq!(
        seen,
        [
            update(17).request().to_vec(),
            gray.request().to_vec(),
            update(-4).request().to_vec(),
            update(30).request().to_vec(),
        ]
    );
}

#[tokio::test]
async fn the_first_update_refused_stops_the_rest() {
    let dir = tempfile::tempdir().expect("a directory");
    let socket = dir.path().join("wmediumd.sock");
    let served = server(&socket, 1, 3);
    let mut wserver = Wserver::connect(&socket).await.expect("connected");
    let error = wserver
        .send(&[update(17), update(18)].map(LinkUpdate::Snr))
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
    let error = wserver
        .send(&[LinkUpdate::Snr(update(17))])
        .await
        .expect_err("closed");
    assert_eq!(error.kind(), "wserver-io");
    assert!(error.to_string().ends_with("wmediumd.sock"), "{error}");
    let missing = Wserver::connect(&dir.path().join("none.sock"))
        .await
        .expect_err("no socket");
    assert_eq!(missing.kind(), "wserver-io");
}
