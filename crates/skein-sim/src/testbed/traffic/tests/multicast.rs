// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the multicast flows (ADR-121) and the broadcasts (ADR-140) on the fake network, on a
//! paused clock.

use std::net::Ipv4Addr;

use rstest::rstest;
use skein_common::radio::groups::{CHAT_GROUP, SA_GROUP};
use skein_common::testing::{node_id, secs};
use skein_sim_model::ids::Seed;
use skein_sim_model::testing;
use skein_sim_model::units::PositiveSeconds;

use super::super::fake_net::{FakeGroup, Made};
use super::super::multicast::{PttDatagram, Report, talkgroup};
use super::*;

/// The seed of the fakes' runs.
const SEED: u64 = 3;

/// Nodes 1, 4 and 7, 150 m apart in a line, each with an attached EUD; node 7's never sends IGMP.
fn line() -> String {
    format!(
        "{}eud = {{ attached = true }}\n{}eud = {{ attached = true }}\n\
         {}eud = {{ attached = true, igmp = false }}\n",
        static_node(1, 0.0),
        static_node(4, 150.0),
        static_node(7, 300.0)
    )
}

/// A datagram row: when, what happened, the sender, its sequence number and its bytes.
type DatagramRow = (Duration, DatagramEvent, NodeId, u64, u16);

/// Flow `flow`'s datagram rows, in the order they were handed over.
fn rows_of(played: &Played, flow: usize) -> Vec<DatagramRow> {
    played
        .rows
        .iter()
        .filter(|&&(f, _)| f == flow)
        .filter_map(|&(_, row)| match row {
            Row::Datagram(records::Datagram {
                t,
                event,
                sender,
                seq,
                bytes,
            }) => Some((t, event, sender, seq, bytes)),
            Row::Stream { .. } | Row::Session { .. } => None,
        })
        .collect()
}

/// The rows of `wanted`'s kind among `rows`.
fn of_kind(rows: &[DatagramRow], wanted: DatagramEventKind) -> Vec<DatagramRow> {
    rows.iter()
        .copied()
        .filter(|&(_, event, ..)| event.kind() == wanted)
        .collect()
}

/// The `received` rows each of `sent` makes at every node of `nodes` but its sender's, at once.
fn received_by_the_others(sent: &[DatagramRow], nodes: &[u8]) -> Vec<DatagramRow> {
    let mut expected: Vec<DatagramRow> = sent
        .iter()
        .flat_map(|&(t, _, sender, seq, bytes)| {
            nodes
                .iter()
                .map(|&n| node_id(n))
                .filter(move |&by| by != sender)
                .map(move |by| {
                    (
                        t,
                        DatagramEvent::Received { by, sent: t },
                        sender,
                        seq,
                        bytes,
                    )
                })
        })
        .collect();
    expected.sort_by_key(sort_key);
    expected
}

/// An order of rows that does not depend on the order of deliveries at one instant.
fn sort_key(row: &DatagramRow) -> (Duration, u8, Option<u8>, u64) {
    let &(t, event, sender, seq, _) = row;
    (t, sender.get(), event.receiver().map(NodeId::get), seq)
}

/// `t` rounded up to the millisecond, as tokio's timers wake.
fn timer_tick(t: Duration) -> Duration {
    Duration::from_millis(u64::try_from(t.as_nanos().div_ceil(1_000_000)).expect("short"))
}

fn sorted(mut rows: Vec<DatagramRow>) -> Vec<DatagramRow> {
    rows.sort_by_key(sort_key);
    rows
}

/// How [`line`]'s EUD `n` receives a group's datagrams: node 7's never joins.
fn group_receiver(group: SocketAddrV4, n: u8) -> Made {
    let membership = if n == 7 {
        Membership::Listens
    } else {
        Membership::Joins
    };
    Made::Group(group, membership)
}

#[rstest]
#[case::cot("cot", |n| group_receiver(SA_GROUP, n), Made::Multicast(Marking::Unmarked))]
#[case::geochat("geochat", |n| group_receiver(CHAT_GROUP, n), Made::Multicast(Marking::Unmarked))]
// Every EUD off a packet socket, whatever its IGMP; each sender may broadcast (ADR-140).
#[case::broadcast("broadcast", |_| Made::BroadcastReceiver, Made::BroadcastSender)]
#[tokio::test(start_paused = true)]
async fn each_reports_sender_sends_at_its_drawn_phase_to_every_other_eud_of_the_run(
    #[case] kind: &str,
    #[case] receiver: fn(u8) -> Made,
    #[case] sender: Made,
) {
    let every = Duration::from_secs(30);
    let net = FakeNet::new(NET_RATE);
    // A second flow to the same group or address, one of whose senders is the first's: the
    // first's receivers get its datagrams too, and leave them out.
    let traffic = format!(
        "[[traffic]]\nkind = \"{kind}\"\nfrom = [4, 1]\nevery_s = 30\nsize_b = 578\n\
         start_s = 10\nduration_s = 90\n\
         [[traffic]]\nkind = \"{kind}\"\nfrom = [7, 1]\nevery_s = 30\nsize_b = 101\n"
    );
    let played = play_plans(&plans_of(&line(), &traffic), &net, secs(120.0)).await;
    let rows = rows_of(&played, 0);
    let mut expected_sent = Vec::new();
    for sender in [4, 1] {
        let phase = report_phase(
            Seed::from(SEED),
            FlowIndex::from(0),
            node_id(sender),
            PositiveSeconds::try_from(every).expect("30 s"),
        );
        // In the window from 10 s to 100 s, at the phase and each 30 s after: three.
        expected_sent.extend((0..3).map(|k| {
            let t = timer_tick(
                secs(10.0)
                    .saturating_add(phase)
                    .saturating_add(every.saturating_mul(k)),
            );
            let to = Destination::Group;
            (
                t,
                DatagramEvent::Sent { to },
                node_id(sender),
                u64::from(k),
                578,
            )
        }));
    }
    let sent = sorted(of_kind(&rows, DatagramEventKind::Sent));
    assert_eq!(sent, sorted(expected_sent));
    assert_eq!(
        sorted(of_kind(&rows, DatagramEventKind::Received)),
        received_by_the_others(&sent, &[1, 4, 7]),
        "every EUD but the sender's, and nothing of the other flow's"
    );
    let other = rows_of(&played, 1);
    assert!(other.iter().all(|&(.., bytes)| bytes == 101), "{other:?}");
    // Each flow's receivers first, then its senders; the second flow opens first, at 0 s.
    let receivers = [1, 4, 7].map(|n| (Endpoint::eud(node_id(n)), receiver(n)));
    let mut made = receivers.to_vec();
    made.extend([
        (Endpoint::eud(node_id(7)), sender),
        (Endpoint::eud(node_id(1)), sender),
    ]);
    made.extend(receivers);
    made.extend([
        (Endpoint::eud(node_id(4)), sender),
        (Endpoint::eud(node_id(1)), sender),
    ]);
    assert_eq!(net.made_as(), made);
}

/// What a test's own receiver at node 4 got: each datagram and its source.
async fn joined_at_node_4(net: &FakeNet, group: SocketAddrV4) -> FakeGroup {
    net.group(Endpoint::node(node_id(4)), group, Membership::Joins)
        .await
        .expect("joined")
}

#[tokio::test(start_paused = true)]
async fn ptt_talkers_take_turns_in_their_order_from_their_nodes_with_rtp_and_reports() {
    let net = FakeNet::new(NET_RATE);
    let (media, control) = talkgroup(testing::talkgroup(3));
    // A receiver of the test's own at node 4's address gets what node 4 gets.
    let heard_media = joined_at_node_4(&net, media).await;
    let heard_control = joined_at_node_4(&net, control).await;
    let traffic = "[[traffic]]\nkind = \"ptt\"\ntalkgroup = 3\ntalkers = [7, 1]\nburst_s = 6\n\
                   every_s = 10\nduration_s = 30\n";
    let played = play_plans(&plans_of(&line(), traffic), &net, secs(35.0)).await;
    let rows = rows_of(&played, 0);
    // Turns at 0 s (node 7), 10 s (node 1) and 20 s (node 7), each 300 frames of 20 ms.
    let turns = [(0_u32, 7), (10, 1), (20, 7)];
    let mut expected_sent = Vec::new();
    let mut frames = [0_u64; 255];
    for &(at, talker) in &turns {
        for j in 0..300_u32 {
            let t = Duration::from_secs(at.into()) + Duration::from_millis(20) * j;
            let seq = &mut frames[usize::from(talker)];
            let to = Destination::Group;
            expected_sent.push((t, DatagramEvent::Sent { to }, node_id(talker), *seq, 72));
            *seq += 1;
        }
    }
    let sent = of_kind(&rows, DatagramEventKind::Sent);
    assert_eq!(sent, expected_sent);
    assert_eq!(
        sorted(of_kind(&rows, DatagramEventKind::Received)),
        received_by_the_others(&sent, &[1, 4, 7]),
        "every node but the talker's"
    );
    let joins = |n, group| {
        (
            Endpoint::node(node_id(n)),
            Made::Group(group, Membership::Joins),
        )
    };
    let cs6 = |n| (Endpoint::node(node_id(n)), Made::Multicast(Marking::Cs6));
    assert_eq!(
        net.made_as(),
        [
            joins(4, media),
            joins(4, control),
            joins(1, media),
            joins(4, media),
            joins(7, media),
            cs6(7),
            cs6(1),
        ],
        "the test's two, every node's listener, then the talkers in their order, marked CS6"
    );
    assert_rtp(&heard_media.drain(), &sent);
    // A report after each turn's first frame and 5 s on: the packets sent until then.
    let reports: Vec<(Vec<u8>, Ipv4Addr)> = [(0, 7, 1), (5, 7, 251), (10, 1, 1), (15, 1, 251)]
        .into_iter()
        .chain([(20, 7, 301), (25, 7, 551)])
        .map(|(at, talker, packets): (u32, u8, u32)| {
            let start = rtp_start(Seed::from(SEED), FlowIndex::from(0), node_id(talker));
            let report = Report {
                ssrc: start.ssrc,
                node: node_id(talker),
                at: Duration::from_secs(at.into()),
                timestamp: start.timestamp.wrapping_add(48_000 * at),
                packets,
                octets: 60 * packets,
            };
            (report.packet(), node_id(talker).management_ip())
        })
        .collect();
    assert_eq!(heard_control.drain(), reports);
}

/// Checks that the RTP datagrams `got` are those of the frames `sent`, in order, a flow that
/// started at 0 s with turns every 10 s: each from its talker's node, with its SSRC, its sequence
/// numbers from its first, timestamps at 48 kHz from the flow's start, and the marker on each
/// turn's first frame; then the frame's header.
fn assert_rtp(got: &[(Vec<u8>, Ipv4Addr)], sent: &[DatagramRow]) {
    assert_eq!(got.len(), sent.len());
    let mut sequence = [0_u16; 255];
    for ((datagram, source), &(t, _, talker, seq, _)) in got.iter().zip(sent) {
        let start = rtp_start(Seed::from(SEED), FlowIndex::from(0), talker);
        let offset = &mut sequence[usize::from(talker.get())];
        let ms = u32::try_from(t.as_millis()).expect("short");
        let expected = PttDatagram::new(
            Rtp {
                talkspurt: if ms % 10_000 == 0 {
                    Talkspurt::Starts
                } else {
                    Talkspurt::Goes
                },
                sequence: start.sequence.wrapping_add(*offset),
                timestamp: start.timestamp.wrapping_add(ms.wrapping_mul(48)),
                ssrc: start.ssrc,
            },
            Header {
                flow: FlowIndex::from(0),
                seq,
                sent: t,
            },
        );
        assert_eq!(
            (&datagram[..], *source),
            (expected.as_bytes(), talker.management_ip()),
            "frame {seq} of node {talker} at {t:?}"
        );
        *offset = offset.wrapping_add(1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_talkspurt_stops_when_the_window_closes() {
    let net = FakeNet::new(NET_RATE);
    let traffic = "[[traffic]]\nkind = \"ptt\"\ntalkgroup = 1\ntalkers = [1, 4]\nburst_s = 6\n\
                   every_s = 10\nduration_s = 13\n";
    let played = play_plans(&plans_of(&line(), traffic), &net, secs(20.0)).await;
    let sent = of_kind(&rows_of(&played, 0), DatagramEventKind::Sent);
    let per_talker = |n| {
        sent.iter()
            .filter(|&&(_, _, s, ..)| s == node_id(n))
            .count()
    };
    // Node 1's whole turn, then node 4's until 13 s: 3 s of it.
    assert_eq!((per_talker(1), per_talker(4)), (300, 150));
    assert!(
        sent.iter().all(|&(t, ..)| t < secs(13.0)),
        "{:?}",
        sent.last()
    );
}

#[test]
fn a_group_counts_a_flows_datagram_from_none_of_its_senders_but_not_one_of_no_flow() {
    let runtime = paused_runtime();
    let mut sent_by = BTreeSet::new();
    let log = logged(|| {
        sent_by = runtime.block_on(async {
            let net = FakeNet::new(NET_RATE);
            let traffic = "[[traffic]]\nkind = \"cot\"\nfrom = [4]\nevery_s = 30\nsize_b = 101\n";
            let plans = plans_of(&line(), traffic);
            // Node 7, which is none of the flow's senders, sends one datagram of the flow to its
            // group and one of no flow; nodes 1 and 4 get both.
            let stray = net
                .multicast(Endpoint::eud(node_id(7)), Marking::Unmarked)
                .await
                .expect("a socket");
            let mut of_the_flow = [0; 101];
            Header {
                flow: FlowIndex::from(0),
                seq: 99,
                sent: Duration::ZERO,
            }
            .write(of_the_flow.first_chunk_mut().expect("the header's slot"));
            let sending = async {
                tokio::time::sleep(secs(1.0)).await;
                for datagram in [&of_the_flow[..], b"no flow's"] {
                    stray.send_to(datagram, SA_GROUP).await.expect("sent");
                }
            };
            let (played, ()) = tokio::join!(play_plans(&plans, &net, secs(70.0)), sending);
            rows_of(&played, 0)
                .into_iter()
                .map(|(_, _, sender, ..)| sender)
                .collect::<BTreeSet<_>>()
        });
    });
    assert_eq!(sent_by, BTreeSet::from([node_id(4)]), "no row of node 7's");
    let mut lines: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once(" left out in the last minute "))
        .map(|(_, line)| line)
        .collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [1, 4].map(|by| format!(
            "kind=flow-sender-unknown count=1 error=a datagram of flow cot-1 at node {by} from \
             10.73.7.100, which none of its senders has"
        )),
        "{log}"
    );
}
