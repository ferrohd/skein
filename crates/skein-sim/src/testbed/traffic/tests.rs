// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the flows on the fake network, on a paused clock.

use std::collections::BTreeSet;
use std::time::Duration;

use rstest::rstest;
use skein_common::identity::NodeId;
use skein_common::testing::{node_id, secs};
use skein_sim_model::testing::static_node;
use strum::VariantArray;
use tokio::time::Instant;

use super::fake_net::FakeNet;
use super::rows::{
    CloseReason, DatagramEvent, DatagramEventKind, Destination, Row, StreamEvent, StreamEventKind,
};
use super::*;
use crate::testbed::csv::Message;
use crate::testbed::fakes::{logged, paused_runtime, run};

/// Bytes a second of the fake network's connections: 1 Mb/s.
const NET_RATE: u64 = 125_000;

/// The plans of `traffic` between `nodes`, `[[nodes]]` tables, in a 600-s run of seed 3.
fn plans_of(nodes: &str, traffic: &str) -> Vec<FlowPlan> {
    let run = run(&format!("{nodes}{traffic}"));
    FlowPlan::of(run.flows(), &Setting::of(&run))
}

/// The plans of `traffic` between nodes 1 and 4, 100 m apart, each with an attached EUD, in a
/// 600-s run.
fn plans(traffic: &str) -> Vec<FlowPlan> {
    plans_of(
        &format!(
            "{}eud = {{ attached = true }}\n{}eud = {{ attached = true }}\n",
            static_node(1, 0.0),
            static_node(4, 100.0)
        ),
        traffic,
    )
}

/// What a play handed the writer.
#[derive(Debug, Default)]
struct Played {
    rows: Vec<(usize, Row)>,
    flushes: usize,
}

/// Plays `traffic` on `net` for `time` from now, the run's t = 0.
async fn play_for(traffic: &str, net: &FakeNet, time: Duration) -> Played {
    play_plans(&plans(traffic), net, time).await
}

/// Plays `plans` on `net` for `time` from now, the run's t = 0.
async fn play_plans(plans: &[FlowPlan], net: &FakeNet, time: Duration) -> Played {
    let (rows, mut receiver) = Rows::channel();
    let collected = tokio::spawn(async move {
        let mut played = Played::default();
        while let Some(message) = receiver.recv().await {
            match message {
                Message::Row((flow, row)) => played.rows.push((flow.position(), row)),
                Message::Flush => played.flushes = played.flushes.saturating_add(1),
            }
        }
        played
    });
    let start = Instant::now();
    tokio::select! {
        error = play(plans, net, &rows, start) => panic!("the flows failed: {error:?}"),
        () = tokio::time::sleep(time) => {}
    }
    drop(rows);
    collected.await.expect("collected")
}

/// The datagram rows of `wanted`'s kind: time, sequence number, bytes and event.
fn datagrams(
    played: &Played,
    wanted: DatagramEventKind,
) -> Vec<(Duration, u64, u16, DatagramEvent)> {
    played
        .rows
        .iter()
        .filter_map(|(_, row)| match *row {
            Row::Datagram(datagram) if datagram.event.kind() == wanted => {
                Some((datagram.t, datagram.seq, datagram.bytes, datagram.event))
            }
            Row::Datagram(_) | Row::Stream { .. } | Row::Session { .. } => None,
        })
        .collect()
}

/// The stream rows: time and event.
fn streams(played: &Played) -> Vec<(Duration, StreamEvent)> {
    played
        .rows
        .iter()
        .filter_map(|(_, row)| match *row {
            Row::Stream { t, event, .. } => Some((t, event)),
            Row::Datagram(_) | Row::Session { .. } => None,
        })
        .collect()
}

/// The bytes of a `received` stream row.
const fn received(event: StreamEvent) -> Option<u64> {
    match event {
        StreamEvent::Received { bytes } => Some(bytes),
        StreamEvent::Connected | StreamEvent::Closed(_) => None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_probe_sends_50_datagrams_a_second_in_its_window_and_each_arrives_with_its_send_time() {
    let net = FakeNet::new(NET_RATE);
    let played = play_for(
        "[[traffic]]\nkind = \"probe\"\nfrom = 1\nto = 4\nstart_s = 10\nduration_s = 10\n",
        &net,
        secs(25.0),
    )
    .await;
    let sent = datagrams(&played, DatagramEventKind::Sent);
    let received = datagrams(&played, DatagramEventKind::Received);
    assert_eq!(sent.len(), 500, "50 a second for 10 s");
    for (k, &(t, seq, bytes, event)) in (0_u32..).zip(&sent) {
        let due = secs(10.0) + Duration::from_millis(20) * k;
        let to = Destination::Node(node_id(4));
        assert_eq!(
            (t, seq, bytes, event),
            (due, u64::from(k), 64, DatagramEvent::Sent { to }),
            "datagram {k}"
        );
    }
    // The fake network delivers at once: each arrives when sent, which its header says.
    let expected: Vec<_> = sent
        .iter()
        .map(|&(t, seq, bytes, _)| {
            let event = DatagramEvent::Received {
                by: node_id(4),
                sent: t,
            };
            (t, seq, bytes, event)
        })
        .collect();
    assert_eq!(received, expected);
    // From node 1's EUD to node 4's: the receiver is made first, then the sender.
    assert_eq!(
        net.made(),
        [Endpoint::eud(node_id(4)), Endpoint::eud(node_id(1))]
    );
    let ends: Vec<(NodeId, Option<NodeId>)> = played
        .rows
        .iter()
        .filter_map(|(_, row)| match *row {
            Row::Datagram(datagram) => Some((datagram.sender, datagram.event.receiver())),
            Row::Stream { .. } | Row::Session { .. } => None,
        })
        .collect();
    assert!(
        ends.iter().all(|&e| e == (node_id(1), Some(node_id(4)))),
        "{ends:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_received_datagram_carries_its_send_time_so_its_row_gives_the_one_way_delay() {
    let latency = Duration::from_millis(30);
    let net = FakeNet::new(NET_RATE).with_latency(latency);
    let played = play_for(
        "[[traffic]]\nkind = \"probe\"\nfrom = 1\nto = 4\nduration_s = 1\n",
        &net,
        secs(2.0),
    )
    .await;
    let sent: Vec<(u64, Duration)> = datagrams(&played, DatagramEventKind::Sent)
        .iter()
        .map(|&(t, seq, ..)| (seq, t))
        .collect();
    let received = datagrams(&played, DatagramEventKind::Received);
    assert_eq!(received.len(), 50);
    for (t, seq, _, event) in received {
        let sent_at = sent
            .iter()
            .find(|&&(s, _)| s == seq)
            .map(|&(_, t)| t)
            .expect("sent");
        let expected = DatagramEvent::Received {
            by: node_id(4),
            sent: sent_at,
        };
        assert_eq!((event, t), (expected, sent_at + latency), "datagram {seq}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_cut_leaves_a_gap_in_the_probes_arrivals_but_none_in_its_sends() {
    let net = FakeNet::new(NET_RATE);
    let now = Instant::now();
    net.cut(now + secs(14.0), now + secs(15.0));
    let played = play_for(
        "[[traffic]]\nkind = \"probe\"\nfrom = 1\nto = 4\nstart_s = 10\nduration_s = 10\n",
        &net,
        secs(25.0),
    )
    .await;
    assert_eq!(datagrams(&played, DatagramEventKind::Sent).len(), 500);
    let arrivals: Vec<Duration> = datagrams(&played, DatagramEventKind::Received)
        .iter()
        .map(|&(t, ..)| t)
        .collect();
    assert_eq!(
        arrivals.len(),
        450,
        "the 50 sent from 14 s to 15 s are lost"
    );
    let gap = arrivals
        .windows(2)
        .map(|pair| pair[1].saturating_sub(pair[0]))
        .max()
        .expect("arrivals");
    assert_eq!(gap, Duration::from_millis(1020), "from 13.98 s to 15.00 s");
}

#[tokio::test(start_paused = true)]
async fn udp_bulk_sends_its_rate_in_datagrams_of_its_size() {
    let net = FakeNet::new(NET_RATE);
    // 0.8 Mb/s in 1000-B datagrams: 100 a second.
    let played = play_for(
        "[[traffic]]\nkind = \"bulk\"\nfrom = 4\nto = 1\nprotocol = \"udp\"\nrate_mbps = 0.8\n\
         size_b = 1000\nduration_s = 5\n",
        &net,
        secs(8.0),
    )
    .await;
    let sent = datagrams(&played, DatagramEventKind::Sent);
    assert_eq!(sent.len(), 500);
    assert_eq!(
        sent.get(1).map(|&(t, ..)| t),
        Some(Duration::from_millis(10))
    );
    assert!(sent.iter().all(|&(.., bytes, _)| bytes == 1000), "{sent:?}");
    assert_eq!(datagrams(&played, DatagramEventKind::Received).len(), 500);
}

#[tokio::test(start_paused = true)]
async fn datagrams_an_unplugged_euds_kernel_refuses_have_no_row() {
    let net = FakeNet::new(NET_RATE);
    net.unplug(crate::testbed::plan::eud_address(node_id(1)));
    let played = play_for(
        "[[traffic]]\nkind = \"probe\"\nfrom = 1\nto = 4\nduration_s = 2\n",
        &net,
        secs(3.0),
    )
    .await;
    assert_eq!(played.rows, [], "never sent, so neither sent nor lost");
}

#[tokio::test(start_paused = true)]
async fn a_stream_connects_and_counts_the_bytes_of_each_second_until_its_window_closes() {
    let net = FakeNet::new(NET_RATE);
    let played = play_for(
        "[[traffic]]\nkind = \"bulk\"\nfrom = 4\nto = 1\nduration_s = 5\n",
        &net,
        secs(9.0),
    )
    .await;
    let rows = streams(&played);
    let (connected, rest) = rows.split_first().expect("rows");
    assert_eq!(*connected, (Duration::ZERO, StreamEvent::Connected));
    let (closed, counted) = rest.split_last().expect("rows");
    assert_eq!(
        *closed,
        (secs(5.0), StreamEvent::Closed(CloseReason::FlowEnded))
    );
    // The network carries a tenth of a second's bytes at a time: a second holds 10 or 11 of them.
    let seconds: Vec<Duration> = counted.iter().map(|&(t, _)| t).collect();
    assert_eq!(
        seconds,
        (1..=5).map(|s| secs(f64::from(s))).collect::<Vec<_>>()
    );
    for &(t, event) in counted {
        let bytes = received(event).unwrap_or_else(|| panic!("{event:?} at {t:?}"));
        assert!((112_500..=137_500).contains(&bytes), "{bytes} B at {t:?}");
    }
    let total: u64 = counted
        .iter()
        .filter_map(|&(_, event)| received(event))
        .sum();
    assert!(
        (612_500..=637_500).contains(&total),
        "{total} B in 5 s at 1 Mb/s"
    );
}

#[tokio::test(start_paused = true)]
async fn a_capped_stream_sends_no_more_than_its_cap() {
    let net = FakeNet::new(NET_RATE);
    // 0.4 Mb/s: 50 000 B a second, in chunks of 1448 B.
    let played = play_for(
        "[[traffic]]\nkind = \"bulk\"\nfrom = 4\nto = 1\nrate_mbps = 0.4\nduration_s = 10\n",
        &net,
        secs(11.0),
    )
    .await;
    let counted: Vec<u64> = streams(&played)
        .iter()
        .filter_map(|&(_, event)| received(event))
        .collect();
    assert_eq!(counted.len(), 10);
    let chunk = u64::from(FULL_SEGMENT);
    for bytes in &counted {
        assert!(
            bytes.abs_diff(50_000) <= chunk,
            "{bytes} B in a second: {counted:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_stream_tries_again_each_second_until_it_connects_and_again_after_a_reset() {
    let net = FakeNet::new(NET_RATE);
    let now = Instant::now();
    // No answer to a SYN until 2.5 s; every connection reset at 6 s.
    net.cut(now, now + secs(2.5));
    let resetting = net.clone();
    let reset = tokio::spawn(async move {
        tokio::time::sleep_until(now + secs(6.0)).await;
        resetting.reset_connections();
    });
    let played = play_for(
        "[[traffic]]\nkind = \"bulk\"\nfrom = 4\nto = 1\nduration_s = 20\n",
        &net,
        secs(21.0),
    )
    .await;
    reset.await.expect("reset");
    let opened_and_closed: Vec<(Duration, StreamEvent)> = streams(&played)
        .into_iter()
        .filter(|&(_, event)| event.kind() != StreamEventKind::Received)
        .collect();
    let [
        (connected, StreamEvent::Connected),
        (reset_at, StreamEvent::Closed(CloseReason::Reset)),
        (again, StreamEvent::Connected),
        (ended, StreamEvent::Closed(CloseReason::FlowEnded)),
    ] = opened_and_closed[..]
    else {
        panic!("{opened_and_closed:?}");
    };
    // Attempts at 0, 1 and 2 s time out after a second each; the one at 3 s connects.
    assert_eq!(connected, secs(3.0));
    // The reset shows at the next write, at most a tenth of a second later; a second after it,
    // the next connection.
    assert!((secs(6.0)..=secs(6.1)).contains(&reset_at), "{reset_at:?}");
    assert_eq!(again, reset_at + RETRY);
    assert_eq!(ended, secs(20.0));
}

#[tokio::test(start_paused = true)]
async fn the_rows_are_written_out_each_second_whatever_runs() {
    let net = FakeNet::new(NET_RATE);
    let played = play_for("", &net, secs(3.5)).await;
    assert_eq!(played.flushes, 3);
}

#[tokio::test(start_paused = true)]
async fn placeholders_make_no_socket_and_write_no_row() {
    let net = FakeNet::new(NET_RATE);
    let traffic = "[[traffic]]\nkind = \"video_source\"\nnode = 4\n\
         [[traffic]]\nkind = \"video_subscribe\"\nnode = 1\nsource = 4\n";
    let played = play_for(traffic, &net, secs(5.0)).await;
    assert_eq!((played.rows, net.made()), (vec![], vec![]));
    let measures: Vec<Option<Measure>> = plans(traffic).iter().map(FlowPlan::measure).collect();
    assert_eq!(measures, [None, None]);
}

#[test]
fn every_flows_file_holds_what_the_model_says_its_asserts_read() {
    // Node 1 is a gateway, for the flows to the internet; node 4 has a camera.
    let nodes = format!(
        "{}eud = {{ attached = true }}\n[nodes.settings]\ngateway.uplink_enabled = true\n\
         {}eud = {{ attached = true }}\n",
        static_node(1, 0.0),
        static_node(4, 100.0)
    );
    let flow = |kind: &str, fields: &str| format!("[[traffic]]\nkind = \"{kind}\"\n{fields}\n");
    let traffic = [
        flow("probe", "from = 1\nto = 4"),
        flow("bulk", "from = 1\nto = 4"),
        flow(
            "bulk",
            "from = 1\nto = 4\nprotocol = \"udp\"\nrate_mbps = 1\nsize_b = 1200",
        ),
        flow("cot", "from = [1, 4]\nevery_s = 30\nsize_b = 578"),
        flow("geochat", "from = [4]\nevery_s = 30\nsize_b = 578"),
        flow(
            "ptt",
            "talkgroup = 1\ntalkers = [1]\nburst_s = 5\nevery_s = 30",
        ),
        flow("tcp_tls", "from = 1\nto = 4\nevery_s = 5\nsize_b = 16384"),
        flow(
            "tcp_tls",
            "from = 4\nto = \"internet\"\nevery_s = 5\nsize_b = 16384",
        ),
        flow("internet", "from = 4"),
        flow("video_source", "node = 4"),
        flow("video_subscribe", "node = 1\nsource = 4"),
        flow("broadcast", "from = [1]\nevery_s = 30\nsize_b = 64"),
    ]
    .concat();
    let run = run(&format!("{nodes}{traffic}"));
    let kinds: BTreeSet<TrafficKind> = run.traffic().iter().map(|f| f.traffic().kind()).collect();
    assert_eq!(
        kinds.len(),
        TrafficKind::VARIANTS.len(),
        "a flow of each kind"
    );
    for (flow, plan) in run
        .traffic()
        .iter()
        .zip(FlowPlan::of(run.flows(), &Setting::of(&run)))
    {
        assert_eq!(plan.measure(), flow.traffic().measure(), "{flow}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_subscription_to_the_viewers_own_node_plays_as_the_video_placeholder() {
    let net = FakeNet::new(NET_RATE);
    let traffic = "[[traffic]]\nkind = \"video_source\"\nnode = 4\n\
         [[traffic]]\nkind = \"video_subscribe\"\nnode = 4\nsource = 4\n";
    let played = play_for(traffic, &net, secs(5.0)).await;
    assert_eq!((played.rows, net.made()), (vec![], vec![]));
    let jobs: Vec<Option<(TrafficKind, PendingTask)>> = plans(traffic)
        .iter()
        .map(|plan| match plan.job {
            Job::Placeholder { kind, until } => Some((kind, until)),
            Job::Datagrams { .. }
            | Job::Stream { .. }
            | Job::Reports(_)
            | Job::Talk(_)
            | Job::Sessions(_) => None,
        })
        .collect();
    assert_eq!(
        jobs,
        [
            Some((TrafficKind::VideoSource, PendingTask::Video)),
            Some((TrafficKind::VideoSubscribe, PendingTask::Video))
        ]
    );
}

#[test]
fn a_pending_tasks_text_form_is_its_id_in_the_backlog() {
    skein_common::testing::assert_text_forms::<PendingTask>(&["S6.02", "A3"]);
}

#[rstest]
// One endpoint of each kind of namespace, its text from a match without a `_` arm: a new kind does
// not compile here until its text is pinned.
#[case::an_euds(Endpoint::eud(node_id(7)))]
#[case::a_nodes(Endpoint::node(node_id(7)))]
fn an_endpoint_reads_as_its_address_in_its_namespace(#[case] endpoint: Endpoint) {
    let text = match endpoint.netns() {
        Netns::Eud(_) => "10.73.7.100 in skein-7-eud",
        Netns::Node(_) => "10.73.7.1 in skein-7",
    };
    assert_eq!(endpoint.to_string(), text);
}

#[rstest]
#[case::made_and_bound_at_its_endpoint(
    SocketError::Make(Endpoint::eud(node_id(7)), io::ErrorKind::AddrInUse.into()),
    "a socket for a flow at 10.73.7.100 in skein-7-eud",
    "flow-socket"
)]
#[case::in_its_endpoints_namespace(
    SocketError::NotHeld(NotHeld(Netns::Eud(node_id(7)))),
    "the testbed holds no network namespace skein-7-eud",
    "netns-not-held"
)]
fn a_flows_socket_that_cannot_be_made_says_where_and_why_in_a_stable_word(
    #[case] error: SocketError,
    #[case] text: &str,
    #[case] kind: &str,
) {
    assert_eq!((error.to_string(), error.kind()), (text.to_owned(), kind));
    assert_eq!(TrafficError::Socket(error).kind(), kind);
}

#[rstest]
// The words are `CloseReason`'s text forms, pinned with them.
#[case::reset(io::ErrorKind::ConnectionReset, CloseReason::Reset)]
#[case::aborted(io::ErrorKind::ConnectionAborted, CloseReason::Aborted)]
#[case::broken_pipe(io::ErrorKind::BrokenPipe, CloseReason::BrokenPipe)]
#[case::timed_out(io::ErrorKind::TimedOut, CloseReason::TimedOut)]
#[case::host_unreachable(io::ErrorKind::HostUnreachable, CloseReason::HostUnreachable)]
#[case::network_unreachable(io::ErrorKind::NetworkUnreachable, CloseReason::NetworkUnreachable)]
#[case::closed_by_the_peer(io::ErrorKind::WriteZero, CloseReason::ClosedByPeer)]
#[case::another_kind(io::ErrorKind::Other, CloseReason::IoError)]
fn a_closed_connection_says_why_in_a_stable_word(
    #[case] kind: io::ErrorKind,
    #[case] reason: CloseReason,
) {
    assert_eq!(close_reason(&kind.into()), reason);
}

mod multicast;

#[test]
fn a_flows_own_socket_counts_what_is_not_the_flows_or_too_long_and_logs_it_once_a_minute() {
    let runtime = paused_runtime();
    let mut seqs = Vec::new();
    let log = logged(|| {
        seqs = runtime.block_on(async {
            let net = FakeNet::new(NET_RATE);
            let plans = plans("[[traffic]]\nkind = \"probe\"\nfrom = 1\nto = 4\nduration_s = 1\n");
            let [plan] = plans.as_slice() else {
                panic!("one flow: {plans:?}");
            };
            let Job::Datagrams { directed, .. } = plan.job else {
                panic!("a datagram flow: {:?}", plan.job);
            };
            let socket = net
                .datagram(Endpoint::eud(directed.receiver()))
                .await
                .expect("the flow's socket");
            let to = SocketAddrV4::new(eud_address(directed.receiver()), socket.port());
            let other = net
                .datagram(Endpoint::eud(directed.sender()))
                .await
                .expect("another socket");
            let header = Header {
                flow: plan.index,
                seq: 0,
                sent: Duration::ZERO,
            };
            let mut of_the_flow = [0; 64];
            header.write(of_the_flow.first_chunk_mut().expect("the header's slot"));
            // Longer than any a flow sends: one that a smaller buffer would have cut short.
            let mut too_long = vec![0; usize::from(DATAGRAM_MAX_BYTES).saturating_add(1)];
            header.write(too_long.first_chunk_mut().expect("the header's slot"));
            let mut of_another_flow = of_the_flow;
            Header {
                flow: FlowIndex::from(plan.index.get().wrapping_add(1)),
                ..header
            }
            .write(
                of_another_flow
                    .first_chunk_mut()
                    .expect("the header's slot"),
            );
            let (rows, mut inbox) = Rows::channel();
            let start = Instant::now();
            let receiving = receive_datagrams(plan, directed, &socket, &rows, start);
            let sending = async {
                for datagram in [&b"no flow's"[..], &too_long, &of_the_flow, &of_another_flow] {
                    other.send_to(datagram, to).await.expect("sent");
                }
                tokio::time::sleep(secs(61.0)).await;
                other.send_to(&of_another_flow, to).await.expect("sent");
                tokio::time::sleep(secs(1.0)).await;
            };
            tokio::select! {
                error = receiving => panic!("the receiver failed: {error:?}"),
                () = sending => {}
            }
            drop(rows);
            let mut seqs = Vec::new();
            while let Some(message) = inbox.recv().await {
                if let Message::Row((_, Row::Datagram(datagram))) = message {
                    seqs.push(datagram.seq);
                }
            }
            seqs
        });
    });
    assert_eq!(seqs, [0], "the flow's own datagram alone is a row");
    let lines: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once(" left out in the last minute "))
        .map(|(_, line)| line)
        .collect();
    // At 60 s, the three of the first minute, by kind; when the receiver stops, the one after.
    assert_eq!(
        lines,
        [
            "kind=flow-datagram-stray count=2 error=64 bytes for flow probe-1 at node 4, not the \
             flow's",
            "kind=flow-datagram-too-long count=1 error=a datagram of flow probe-1 at node 4 of \
             1473 bytes, longer than any flow sends",
            "kind=flow-datagram-stray count=1 error=64 bytes for flow probe-1 at node 4, not the \
             flow's",
        ],
        "{log}"
    );
}
