// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the verdicts: each metric's samples from hand-made records, worked out by hand.

use std::time::Duration;

use rstest::rstest;
use skein_common::radio::{Band, Khz, PeerLink};
use skein_common::testing::{ms, node_id, secs};

use super::*;
use crate::ids::Link;
use crate::records::{
    AirtimeCategory, AirtimeSample, Answered, ChannelSecond, Datagram, DatagramEvent, Destination,
    FlowRecords, InterfaceSample, Progress, RouteSample, Session, SessionEnd, SessionFailure,
    StationSample, StreamSecond,
};
use crate::scenario::{Acted, EventKind, Scenario, TrendAggregation};
use crate::testing::{flow_name, percent, played, static_node, threshold};
use crate::units::count_f64;
use crate::verdict::test_support::Samples;

/// Nodes 1 and 3 with EUDs, 2 without; a flow of each kind with a file, between them; then
/// `asserts`, each the fields of an `[[assert]]` table.
fn run(asserts: &[&str]) -> Run {
    let node = |n: u8, eud: &str| static_node(n, f64::from(n) * 100.0) + eud;
    let mut text = format!(
        "name = \"verdicts\"\nduration_s = 60\nseed = 1\n{}{}{}\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 3\nstart_s = 10\n\
         duration_s = 20\n\
         [[traffic]]\nkind = \"cot\"\nname = \"c\"\nfrom = [1, 3]\nevery_s = 30\nsize_b = 578\n\
         [[traffic]]\nkind = \"ptt\"\nname = \"talk\"\ntalkgroup = 1\ntalkers = [1]\n\
         burst_s = 5\nevery_s = 30\n\
         [[traffic]]\nkind = \"bulk\"\nname = \"s\"\nfrom = 1\nto = 3\nstart_s = 10\n\
         duration_s = 5\n\
         [[traffic]]\nkind = \"bulk\"\nname = \"u\"\nfrom = 3\nto = 1\nprotocol = \"udp\"\n\
         rate_mbps = 1\nsize_b = 1250\nstart_s = 10\nduration_s = 5\n\
         [[traffic]]\nkind = \"tcp_tls\"\nname = \"t\"\nfrom = 1\nto = 3\nevery_s = 5\n\
         size_b = 16384\n\
         [[traffic]]\nkind = \"broadcast\"\nname = \"b\"\nfrom = [3]\nevery_s = 30\nsize_b = 64\n",
        node(1, "eud = { attached = true }\n"),
        node(2, ""),
        node(3, "eud = { attached = true }\n"),
    );
    for fields in asserts {
        text.push_str("[[assert]]\n");
        text.push_str(fields);
        text.push('\n');
    }
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run()
}

/// A datagram of 1250 B that `sender` sent at `t` ms, its `seq`-th, to `to`.
fn sent(t: u64, sender: u8, seq: u64, to: Destination) -> Datagram {
    Datagram {
        t: ms(t),
        event: DatagramEvent::Sent { to },
        sender: node_id(sender),
        seq,
        bytes: 1250,
    }
}

/// `sender`'s `seq`-th datagram of 1250 B, sent at `at` ms, that `by` got at `t` ms.
fn got(t: u64, sender: u8, seq: u64, by: u8, at: u64) -> Datagram {
    Datagram {
        t: ms(t),
        event: DatagramEvent::Received {
            by: node_id(by),
            sent: ms(at),
        },
        sender: node_id(sender),
        seq,
        bytes: 1250,
    }
}

fn to(n: u8) -> Destination {
    Destination::Node(node_id(n))
}

/// A run measured for its whole 60 s, with these flows' records.
fn measured(flows: Vec<(&str, FlowRecords)>) -> Measurements {
    Measurements {
        end: Duration::from_secs(60),
        flows: flows
            .into_iter()
            .map(|(name, records)| (flow_name(name), records))
            .collect(),
        ..Measurements::default()
    }
}

/// The verdict of each threshold of each assert, in order, with its count of samples.
fn verdicts(run: &Run, measured: &Measurements) -> Vec<(u64, Vec<Verdict>)> {
    judge(Fitting::own(run), measured)
        .expect("judged")
        .into_iter()
        .map(|j| (j.count(), j.verdicts.iter().map(|&(_, v)| v).collect()))
        .collect()
}

/// Each assert's samples, in order.
fn samples(run: &Run, measured: &Measurements) -> Vec<Samples> {
    judge(Fitting::own(run), measured)
        .expect("judged")
        .into_iter()
        .map(|j| match j.judged {
            Judged::Trend { samples, .. } => Samples::Trend(samples),
            Judged::Rate { samples, .. } => Samples::Rate(samples),
        })
        .collect()
}

fn pass(value: f64) -> Verdict {
    Verdict::Pass { value }
}

fn fail(value: f64) -> Verdict {
    Verdict::Fail { value }
}

#[test]
fn delivered_counts_each_expected_receiver_of_each_datagram_sent_in_the_window() {
    let run = run(&[
        "metric = \"delivered\"\nflow = \"p\"\nthresholds = [\"rate >= 0.75\", \"count == 4\"]",
        "metric = \"delivered\"\nflow = \"p\"\nstart_s = 10.03\nthresholds = [\"rate > 0.5\"]",
        "metric = \"delivered\"\nflow = \"p\"\nsender = 3\nthresholds = [\"rate == 1\"]",
        "metric = \"delivered\"\nflow = \"c\"\nthresholds = [\"rate == 0.5\", \"count == 2\"]",
        "metric = \"delivered\"\nflow = \"c\"\nreceiver = 3\nthresholds = [\"rate == 1\"]",
        "metric = \"delivered\"\nflow = \"talk\"\nthresholds = [\"rate == 0.5\", \"count == 2\"]",
        "metric = \"delivered\"\nflow = \"talk\"\nreceiver = 3\nthresholds = [\"rate == 0\"]",
        "metric = \"delivered\"\nflow = \"b\"\nthresholds = [\"rate == 1\", \"count == 1\"]",
    ]);
    let measured = measured(vec![
        (
            "p",
            // Four sent to node 3, from 10 s; the third lost, the fourth received twice, the
            // first only after the window's end: delivered whenever it arrives.
            FlowRecords::Datagrams(vec![
                sent(10_000, 1, 0, to(3)),
                sent(10_020, 1, 1, to(3)),
                got(10_025, 1, 1, 3, 10_020),
                sent(10_040, 1, 2, to(3)),
                sent(10_060, 1, 3, to(3)),
                got(10_064, 1, 3, 3, 10_060),
                got(10_065, 1, 3, 3, 10_060),
                got(59_999, 1, 0, 3, 10_000),
            ]),
        ),
        (
            "c",
            // Each sender's to the SA group, for the other's EUD; node 2, without one, is not
            // expected, and what it got counts for nothing.
            FlowRecords::Datagrams(vec![
                sent(1_000, 1, 0, Destination::Group),
                got(1_004, 1, 0, 3, 1_000),
                got(1_004, 1, 0, 2, 1_000),
                sent(2_000, 3, 0, Destination::Group),
            ]),
        ),
        (
            "talk",
            // The talker's to the talkgroup: for every other node, with or without an EUD.
            FlowRecords::Datagrams(vec![
                sent(1_000, 1, 0, Destination::Group),
                got(1_003, 1, 0, 2, 1_000),
            ]),
        ),
        (
            "b",
            // Node 3's to the subnet's broadcast address: for every other EUD, as SA's; node 2,
            // without one, is not expected (ADR-140).
            FlowRecords::Datagrams(vec![
                sent(3_000, 3, 0, Destination::Group),
                got(3_002, 3, 0, 1, 3_000),
                got(3_002, 3, 0, 2, 3_000),
            ]),
        ),
    ]);
    assert_eq!(
        verdicts(&run, &measured),
        [
            (4, vec![pass(0.75), pass(4.0)]),
            (2, vec![fail(0.5)]),
            (0, vec![Verdict::NoData]),
            (2, vec![pass(0.5), pass(2.0)]),
            (1, vec![pass(1.0)]),
            (2, vec![pass(0.5), pass(2.0)]),
            (1, vec![pass(0.0)]),
            (1, vec![pass(1.0), pass(1.0)]),
        ]
    );
}

#[test]
fn delay_is_each_arrival_less_its_sending_and_pdv_less_its_pairs_lowest() {
    let run = run(&[
        "metric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"min == 0.004\", \"max == 0.01\", \
         \"med == 0.006\"]",
        // Sent in [10.01, 10.03) s: the second only.
        "metric = \"delay_s\"\nflow = \"p\"\nstart_s = 10.01\nduration_s = 0.02\n\
         thresholds = [\"max == 0.01\", \"count == 1\"]",
        "metric = \"pdv_s\"\nflow = \"p\"\nthresholds = [\"max == 0.006\", \"min == 0\"]",
        // Each pair's lowest: 5 ms one way, 20 ms the other.
        "metric = \"pdv_s\"\nflow = \"c\"\nthresholds = [\"max == 0.002\", \"count == 4\"]",
        "metric = \"delay_s\"\nflow = \"c\"\nsender = 3\nthresholds = [\"min == 0.02\"]",
    ]);
    let measured = measured(vec![
        (
            "p",
            FlowRecords::Datagrams(vec![
                sent(10_000, 1, 0, to(3)),
                got(10_004, 1, 0, 3, 10_000),
                sent(10_020, 1, 1, to(3)),
                got(10_030, 1, 1, 3, 10_020),
                sent(10_040, 1, 2, to(3)),
                got(10_046, 1, 2, 3, 10_040),
            ]),
        ),
        (
            "c",
            FlowRecords::Datagrams(vec![
                got(1_005, 1, 0, 3, 1_000),
                got(2_007, 1, 1, 3, 2_000),
                got(1_020, 3, 0, 1, 1_000),
                got(2_021, 3, 1, 1, 2_000),
            ]),
        ),
    ]);
    assert_eq!(
        verdicts(&run, &measured),
        [
            (3, vec![pass(0.004), pass(0.01), pass(0.006)]),
            (1, vec![pass(0.01), pass(1.0)]),
            (3, vec![pass(0.006), pass(0.0)]),
            (4, vec![pass(0.002), pass(4.0)]),
            (2, vec![pass(0.02)]),
        ]
    );
}

#[test]
fn a_gap_is_the_silence_between_two_arrivals_of_one_pair() {
    let run = run(&[
        "metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\", \"count == 4\"]",
        // Arrivals in [10, 11) s only.
        "metric = \"gap_s\"\nflow = \"p\"\nstart_s = 10\nduration_s = 1\n\
         thresholds = [\"max == 0.02\", \"count == 2\"]",
        // The two pairs' arrivals interleave: no gap spans both.
        "metric = \"gap_s\"\nflow = \"c\"\nthresholds = [\"max == 2\", \"count == 2\"]",
    ]);
    let arrival = |t: u64| got(t, 1, 0, 3, t);
    let measured = measured(vec![
        (
            "p",
            FlowRecords::Datagrams(
                [10_000, 10_020, 10_040, 11_040, 11_060]
                    .map(arrival)
                    .to_vec(),
            ),
        ),
        (
            "c",
            FlowRecords::Datagrams(vec![
                got(1_000, 1, 0, 3, 1_000),
                got(2_000, 3, 0, 1, 2_000),
                got(3_000, 1, 1, 3, 3_000),
                got(4_000, 3, 1, 1, 4_000),
            ]),
        ),
    ]);
    assert_eq!(
        verdicts(&run, &measured),
        [
            (4, vec![fail(1.0), pass(4.0)]),
            (2, vec![pass(0.02), pass(2.0)]),
            (2, vec![pass(2.0), pass(2.0)]),
        ]
    );
}

#[test]
fn a_reroute_is_the_longest_silence_from_its_event_to_the_next_and_infinite_without_recovery() {
    let run = run(&[
        // The three cuts in the probe's window: 3.5 s, 4 s, and no recovery.
        "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"\n\
         thresholds = [\"max < 30\", \"count == 3\", \"min == 3.5\"]",
        // Only the first cut, until the window's end at 25 s.
        "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"\nduration_s = 25\n\
         thresholds = [\"max == 3.5\", \"count == 1\"]",
        // The second and the third.
        "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"\nstart_s = 26\n\
         thresholds = [\"min == 4\", \"count == 2\"]",
        // The restore, until the window's end: the second cut's silence is in it.
        "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_restore\"\n\
         thresholds = [\"max == 4\"]",
        "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"node_down\"\nthresholds = [\"max < 30\"]",
    ]);
    // Every 0.5 s from 10 s to the probe's window's end at 30 s, but none from 20 s to 23.5 s,
    // nor from 25 s to 29 s.
    let silent = |t: u64| (20_001..23_500).contains(&t) || (25_001..29_000).contains(&t);
    let arrivals: Vec<Datagram> = (0_u64..40)
        .map(|i| 10_000 + 500 * i)
        .filter(|&t| !silent(t))
        .map(|t| got(t, 1, 0, 3, t))
        .collect();
    let mut measured = measured(vec![("p", FlowRecords::Datagrams(arrivals))]);
    // Link events of link 1–3: a reroute takes any event of its kind, whatever it acts on.
    let event = |at: u64, kind| {
        played(
            ms(at),
            kind,
            Acted::Link(Link::new(node_id(1), node_id(3)).expect("two nodes")),
            None,
        )
    };
    measured.events = vec![
        // Before the probe's window, and after it: not the probe's.
        event(5_000, EventKind::LinkCut),
        event(20_200, EventKind::LinkCut),
        event(23_700, EventKind::LinkRestore),
        event(26_000, EventKind::LinkCut),
        // After the last arrival.
        event(29_700, EventKind::LinkCut),
        event(35_000, EventKind::LinkCut),
    ];
    assert_eq!(
        verdicts(&run, &measured),
        [
            (3, vec![fail(f64::INFINITY), pass(3.0), pass(3.5)]),
            (1, vec![pass(3.5), pass(1.0)]),
            (2, vec![pass(4.0), pass(2.0)]),
            (1, vec![pass(4.0)]),
            (0, vec![Verdict::NoData]),
        ]
    );
}

#[test]
fn throughput_counts_each_whole_second_of_the_flows_window_even_an_empty_one() {
    let run = run(&[
        // The UDP bulk's window, [10, 15) s: 0.03, 0, 1, 0.5 and 0 Mbit/s.
        "metric = \"throughput_mbps\"\nflow = \"u\"\nthresholds = [\"count == 5\", \"max == 1\", \
         \"min == 0\", \"med == 0.03\"]",
        // Cut to [12.5, 15): two whole seconds.
        "metric = \"throughput_mbps\"\nflow = \"u\"\nstart_s = 12.5\n\
         thresholds = [\"count == 2\"]",
        "metric = \"throughput_mbps\"\nflow = \"u\"\nreceiver = 3\nthresholds = [\"count == 0\"]",
        // The TCP bulk's seconds in its window, [10, 15) s; the one after is draining.
        "metric = \"throughput_mbps\"\nflow = \"s\"\nthresholds = [\"count == 5\", \"min == 0\", \
         \"max == 8\"]",
        "metric = \"throughput_mbps\"\nflow = \"s\"\nsender = 3\nthresholds = [\"count == 0\"]",
    ]);
    let mut udp = vec![sent(10_000, 3, 0, to(1))];
    let mut seq = 0..;
    let mut at = |t: u64| got(t, 3, seq.next().unwrap_or_default(), 1, t);
    udp.extend([10_000, 10_500, 10_999].map(&mut at));
    udp.extend((0..100).map(|i| at(12_000 + 5 * i)));
    udp.extend((0..50).map(|i| at(13_000 + 5 * i)));
    // After the window.
    udp.push(at(15_200));
    let second = |t: u64, bytes| StreamSecond {
        t: Duration::from_secs(t),
        bytes,
    };
    let measured = measured(vec![
        ("u", FlowRecords::Datagrams(udp)),
        (
            "s",
            FlowRecords::Stream(vec![
                second(11, 1_000_000),
                second(12, 0),
                second(13, 500_000),
                second(14, 1_000_000),
                second(15, 1_000_000),
                second(16, 250_000),
            ]),
        ),
    ]);
    assert_eq!(
        verdicts(&run, &measured),
        [
            (5, vec![pass(5.0), pass(1.0), pass(0.0), pass(0.03)]),
            (2, vec![pass(2.0)]),
            (0, vec![Verdict::NoData]),
            (5, vec![pass(5.0), pass(0.0), pass(8.0)]),
            (0, vec![Verdict::NoData]),
        ]
    );
}

#[rstest]
#[case::the_largest_u32(u64::from(u32::MAX), 4_294_967_295.0)]
#[case::two_to_the_32(1 << 32, 4_294_967_296.0)]
#[case::five_gib(5 << 30, 5_368_709_120.0)]
#[case::two_to_the_53(1 << 53, 9_007_199_254_740_992.0)]
fn a_count_above_2_to_the_32_converts_exactly(#[case] n: u64, #[case] expected: f64) {
    assert_eq!(count_f64(n), expected);
}

#[test]
fn a_second_of_5_gib_is_its_throughput_in_full() {
    // A second of 5 GiB at the TCP bulk's receiver: 42 949.67296 Mbit/s, where a count capped at
    // 2³² − 1 bytes gave 34 359.73836.
    let run =
        run(&["metric = \"throughput_mbps\"\nflow = \"s\"\nthresholds = [\"max > 34359.73836\"]"]);
    let five_gib = StreamSecond {
        t: Duration::from_secs(11),
        bytes: 5 << 30,
    };
    let measured = measured(vec![("s", FlowRecords::Stream(vec![five_gib]))]);
    assert_eq!(verdicts(&run, &measured), [(1, vec![pass(42_949.672_96)])]);
}

#[test]
fn a_session_metric_takes_each_session_started_in_the_window_that_got_there() {
    let run = run(&[
        "metric = \"completed\"\nflow = \"t\"\nthresholds = [\"rate == 0.5\", \"count == 4\"]",
        "metric = \"completed\"\nflow = \"t\"\nduration_s = 10\nthresholds = [\"rate == 1\"]",
        "metric = \"handshake_s\"\nflow = \"t\"\nthresholds = [\"count == 3\", \"max == 0.04\"]",
        "metric = \"ttfb_s\"\nflow = \"t\"\nthresholds = [\"count == 2\", \"min == 0.05\"]",
        "metric = \"ttlb_s\"\nflow = \"t\"\nthresholds = [\"count == 2\", \"max == 0.3\"]",
    ]);
    let session = |number, started: u64, end| Session {
        number,
        started: Duration::from_secs(started),
        end,
        bytes: 16_384,
        mss: Some(1448),
    };
    let completed = |handshake, first_byte, last_byte| {
        SessionEnd::Completed(Answered {
            connect: ms(10),
            handshake: ms(handshake),
            first_byte: ms(first_byte),
            last_byte: ms(last_byte),
        })
    };
    let failed = |failure, progress| SessionEnd::Failed { failure, progress };
    let measured = measured(vec![(
        "t",
        FlowRecords::Sessions(vec![
            session(0, 0, completed(30, 50, 250)),
            session(1, 5, completed(40, 60, 300)),
            session(
                2,
                10,
                failed(
                    SessionFailure::TransferTimeout,
                    Progress::Handshaken {
                        connect: ms(10),
                        handshake: ms(35),
                    },
                ),
            ),
            session(
                3,
                15,
                failed(SessionFailure::ConnectTimeout, Progress::Connecting),
            ),
        ]),
    )]);
    assert_eq!(
        verdicts(&run, &measured),
        [
            (4, vec![pass(0.5), pass(4.0)]),
            (2, vec![pass(1.0)]),
            (3, vec![pass(3.0), pass(0.04)]),
            (2, vec![pass(2.0), pass(0.05)]),
            (2, vec![pass(2.0), pass(0.3)]),
        ]
    );
}

#[test]
fn an_airtime_metric_takes_each_bands_second_that_starts_in_the_window() {
    let run = run(&[
        "metric = \"control_pct\"\nthresholds = [\"count == 4\", \"max == 4\"]",
        "metric = \"control_pct\"\nband = \"mesh5\"\nthresholds = [\"max == 2\"]",
        "metric = \"flood_pct\"\nband = \"mesh24\"\nthresholds = [\"avg == 0.5\"]",
        "metric = \"busy_pct\"\nstart_s = 1\nthresholds = [\"count == 2\", \"max == 40\"]",
    ]);
    let second = |t, band, busy_pct, control_pct, flood_pct| ChannelSecond {
        t: Duration::from_secs(t),
        band,
        busy_pct: percent(busy_pct),
        control_pct: percent(control_pct),
        flood_pct: percent(flood_pct),
    };
    let mut measured = measured(Vec::new());
    measured.channel = vec![
        second(0, Band::Mesh24, 30.0, 3.0, 1.0),
        second(0, Band::Mesh5, 10.0, 1.0, 0.0),
        second(1, Band::Mesh24, 40.0, 4.0, 0.0),
        second(1, Band::Mesh5, 20.0, 2.0, 0.0),
    ];
    assert_eq!(
        verdicts(&run, &measured),
        [
            (4, vec![pass(4.0), pass(4.0)]),
            (2, vec![pass(2.0)]),
            (2, vec![pass(0.5)]),
            (2, vec![pass(2.0), pass(40.0)]),
        ]
    );
}

#[test]
fn a_run_stopped_early_has_no_samples_after_its_stop() {
    let run = run(&[
        "metric = \"busy_pct\"\nthresholds = [\"count == 2\"]",
        "metric = \"busy_pct\"\nstart_s = 1\nthresholds = [\"count == 1\"]",
        "metric = \"busy_pct\"\nstart_s = 2\nthresholds = [\"count == 1\"]",
    ]);
    let mut measured = measured(Vec::new());
    measured.end = ms(1_500);
    measured.channel = [0, 1, 2]
        .map(|t| ChannelSecond {
            t: Duration::from_secs(t),
            band: Band::Mesh24,
            busy_pct: percent(1.0),
            control_pct: percent(0.0),
            flood_pct: percent(0.0),
        })
        .to_vec();
    // [1, 1.5) s holds the second that starts at 1 s; [2, 1.5) s none.
    assert_eq!(
        verdicts(&run, &measured),
        [
            (2, vec![pass(2.0)]),
            (1, vec![pass(1.0)]),
            (0, vec![Verdict::NoData])
        ]
    );
}

#[rstest]
#[case::a_pass(pass(1.25), "pass", "p(95) = 1.25, < 1.5")]
#[case::a_fail(fail(2.0), "fail", "p(95) = 2, not < 1.5")]
#[case::an_infinite_fail(fail(f64::INFINITY), "fail", "p(95) = inf, not < 1.5")]
#[case::no_data(Verdict::NoData, "no-data", "no samples in the window")]
fn a_verdict_gives_its_reason_and_its_label(
    #[case] verdict: Verdict,
    #[case] kind: &str,
    #[case] reason: &str,
) {
    assert_eq!(verdict.kind(), kind);
    assert_eq!(verdict.reason(threshold("p(95) < 1.5")).to_string(), reason);
}

#[test]
fn a_verdict_of_samples_holds_their_aggregation() {
    let thresholds = NonEmpty::new(threshold("p(95) < 1.5").fit().expect("of numbers"));
    let numbers = Numbers::Values(vec![1.0]);
    assert_eq!(
        super::verdicts(&thresholds, |a: TrendAggregation| numbers.aggregate(a)),
        NonEmpty::new((threshold("p(95) < 1.5"), pass(1.0)))
    );
    assert_eq!(
        Verdict::of(threshold("p(95) < 1.5"), None),
        Verdict::NoData,
        "no samples"
    );
}

#[rstest]
#[case::no_records(Vec::new(), "verdict-no-records")]
#[case::records_of_another_kind(
    vec![("p", FlowRecords::Stream(Vec::new()))],
    "verdict-other-records"
)]
fn a_flow_without_its_records_or_with_another_kinds_cannot_be_judged(
    #[case] records: Vec<(&str, FlowRecords)>,
    #[case] error: &str,
) {
    let run = run(&["metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]"]);
    assert_eq!(
        judge(Fitting::own(&run), &measured(records))
            .map(|j| j.len())
            .map_err(|e| e.kind()),
        Err(error)
    );
}

/// A run of 30 s of `nodes`, each with an EUD, and one flow of `kind` named `flow` from 1 to 3.
fn other_of(nodes: &[u8], kind: &str, flow: &str) -> Run {
    let nodes: String = nodes
        .iter()
        .map(|&n| static_node(n, 0.0) + "eud = { attached = true }\n")
        .collect();
    let text = format!(
        "name = \"other\"\nduration_s = 30\nseed = 9\n{nodes}\
         [[traffic]]\nkind = \"{kind}\"\nname = \"{flow}\"\nfrom = 1\nto = 3\n"
    );
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run()
}

/// [`other_of`] with a probe.
fn other(nodes: &[u8], flow: &str) -> Run {
    other_of(nodes, "probe", flow)
}

#[rstest]
#[case::other_asserts(
    run(&[]),
    run(&["metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]"]),
    Ok(())
)]
#[case::fewer_flows(run(&[]), other(&[1, 2, 3], "p"), Err(Misfit::Flows))]
#[case::the_same(other(&[1, 2, 3], "p"), other(&[1, 2, 3], "p"), Ok(()))]
#[case::other_nodes(other(&[1, 2, 3], "p"), other(&[1, 3], "p"), Err(Misfit::Nodes))]
#[case::another_name(other(&[1, 2, 3], "p"), other(&[1, 2, 3], "q"), Err(Misfit::Flows))]
#[case::another_kind(
    other(&[1, 2, 3], "p"),
    other_of(&[1, 2, 3], "bulk", "p"),
    Err(Misfit::Flows)
)]
fn another_scenarios_asserts_judge_a_run_of_the_same_nodes_and_flows(
    #[case] recorded: Run,
    #[case] against: Run,
    #[case] fit: Result<(), Misfit>,
) {
    // A fit judges the run by the other scenario's asserts.
    assert_eq!(
        fits(&recorded, &against).map(Fitting::asserts),
        fit.map(|()| against.asserts())
    );
}

#[test]
fn the_routing_metrics_are_judged_from_the_routes_rows_and_the_events() {
    let run = run(&[
        "metric = \"formation_s\"\nthresholds = [\"count == 3\", \"max == 2\"]",
        "metric = \"formation_s\"\nnode = 3\nstart_s = 5\nthresholds = [\"max == 1\"]",
        "metric = \"route_switch_s\"\nevent = \"link_cut\"\nthresholds = [\"max == 3\", \"count == 1\"]",
        "metric = \"route_changes_per_min\"\nnode = 1\noriginator = 3\nthresholds = [\"max == 2\"]",
        "metric = \"looped\"\nthresholds = [\"rate == 0\", \"count == 21\"]",
    ]);
    let route = |t: u64, node: u8, originator: u8, next_hop: u8| RouteSample {
        t: Duration::from_secs(t),
        node: node_id(node),
        originator: node_id(originator),
        next_hop: node_id(next_hop),
        band: Band::Mesh24,
    };
    let mut measured = measured(Vec::new());
    // Nodes 1 and 2 have full tables at 1 s, node 3 at 2 s; at 10 s, the cut of 1–3 moves node 1's
    // route to 3 through node 2 by 13 s; node 3 never routes to 1 again but directly.
    measured.routes = vec![
        route(1, 1, 2, 2),
        route(1, 1, 3, 3),
        route(1, 2, 1, 1),
        route(1, 2, 3, 3),
        route(1, 3, 2, 2),
        route(2, 3, 1, 2),
        route(2, 3, 2, 2),
        route(6, 3, 1, 2),
        route(6, 3, 2, 2),
        route(9, 1, 3, 3),
        route(11, 1, 3, 3),
        route(13, 1, 3, 2),
        route(14, 1, 3, 3),
    ];
    measured.events = vec![played(
        Duration::from_secs(10),
        EventKind::LinkCut,
        Acted::Link(Link::new(node_id(1), node_id(3)).expect("two nodes")),
        None,
    )];
    assert_eq!(
        verdicts(&run, &measured),
        [
            (3, vec![pass(3.0), pass(2.0)]),
            (1, vec![pass(1.0)]),
            (1, vec![pass(3.0), pass(1.0)]),
            (1, vec![pass(2.0)]),
            // The seconds with dumps (1, 2, 6, 9, 11, 13, 14), towards each of the 3 nodes.
            (21, vec![pass(0.0), pass(21.0)]),
        ]
    );
}

#[test]
fn the_link_channel_and_airtime_metrics_are_judged_from_their_rows() {
    let run = run(&[
        "metric = \"peers\"\nnode = 3\nband = \"mesh5\"\nthresholds = [\"count == 3\", \"min == 0\", \"max == 1\"]",
        "metric = \"on_channel\"\nband = \"mesh5\"\nthresholds = [\"rate == 0.75\"]",
        "metric = \"channel_mhz\"\nnode = 3\nband = \"mesh5\"\nstart_s = 4\n\
         thresholds = [\"max == 5500\"]",
        "metric = \"channel_move_s\"\nthresholds = [\"max == 2\", \"count == 1\"]",
        "metric = \"frames\"\ncategory = \"fragment\"\nthresholds = [\"count == 2\", \"max == 4\"]",
        "metric = \"airtime_pct\"\ncategory = \"fragment\"\nband = \"mesh24\"\n\
         thresholds = [\"max == 0.1\"]",
    ]);
    let interface = |t: u64, node: u8, mhz: Option<u32>| InterfaceSample {
        t: ms(t),
        node: node_id(node),
        band: Band::Mesh5,
        frequency: mhz.map(Khz::from_mhz),
    };
    let established = |t: u64, node: u8| StationSample {
        t: ms(t),
        node: node_id(node),
        band: Band::Mesh5,
        plink: Some(PeerLink::Established),
    };
    let mut measured = measured(Vec::new());
    // Node 3 on 5660 MHz with a peer; the radar at 2.5 s moves it to 5500 MHz by 4.5 s. Node 1's
    // mesh5 is on no channel.
    measured.interfaces = vec![
        interface(2_000, 3, Some(5660)),
        interface(4_500, 3, Some(5500)),
        interface(5_000, 3, Some(5500)),
        interface(2_000, 1, None),
    ];
    measured.stations = vec![established(2_010, 3), established(4_510, 3)];
    measured.events = vec![played(
        ms(2_500),
        EventKind::Radar,
        Acted::Node(node_id(3)),
        Some(Band::Mesh5),
    )];
    let second = |t: u64, band| ChannelSecond {
        t: Duration::from_secs(t),
        band,
        busy_pct: percent(0.0),
        control_pct: percent(0.0),
        flood_pct: percent(0.0),
    };
    measured.channel = vec![second(1, Band::Mesh24), second(1, Band::Mesh5)];
    measured.airtime = vec![AirtimeSample {
        t: Duration::from_secs(1),
        band: Band::Mesh24,
        node: Some(node_id(1)),
        category: AirtimeCategory::Fragment,
        frames: 4,
        airtime: Duration::from_micros(1_000),
    }];
    assert_eq!(
        verdicts(&run, &measured),
        [
            // The dump at 5 s has no stations after it.
            (3, vec![pass(3.0), pass(0.0), pass(1.0)]),
            (4, vec![pass(0.75)]),
            (2, vec![pass(5500.0)]),
            (1, vec![pass(2.0), pass(1.0)]),
            (2, vec![pass(2.0), pass(4.0)]),
            (1, vec![pass(0.1)]),
        ]
    );
}

#[test]
fn each_sample_is_at_its_sending_silence_event_second_or_session() {
    let run = run(&[
        "metric = \"delivered\"\nflow = \"p\"\nthresholds = [\"rate == 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "metric = \"pdv_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"\nthresholds = [\"max < 1\"]",
        "metric = \"throughput_mbps\"\nflow = \"s\"\nthresholds = [\"max < 10\"]",
        "metric = \"completed\"\nflow = \"t\"\nthresholds = [\"rate == 1\"]",
        "metric = \"handshake_s\"\nflow = \"t\"\nthresholds = [\"max < 1\"]",
        "metric = \"busy_pct\"\nthresholds = [\"max < 100\"]",
    ]);
    let session = |number, started: u64, end| Session {
        number,
        started: Duration::from_secs(started),
        end,
        bytes: 16_384,
        mss: Some(1448),
    };
    let mut measured = measured(vec![
        (
            "p",
            // The third is lost.
            FlowRecords::Datagrams(vec![
                sent(10_000, 1, 0, to(3)),
                got(10_004, 1, 0, 3, 10_000),
                sent(10_020, 1, 1, to(3)),
                got(10_030, 1, 1, 3, 10_020),
                sent(10_040, 1, 2, to(3)),
            ]),
        ),
        (
            "s",
            // The second that ends at 11 s.
            FlowRecords::Stream(vec![StreamSecond {
                t: Duration::from_secs(11),
                bytes: 1_000_000,
            }]),
        ),
        (
            "t",
            FlowRecords::Sessions(vec![
                session(
                    0,
                    5,
                    SessionEnd::Completed(Answered {
                        connect: ms(10),
                        handshake: ms(30),
                        first_byte: ms(50),
                        last_byte: ms(250),
                    }),
                ),
                session(
                    1,
                    20,
                    SessionEnd::Failed {
                        failure: SessionFailure::ConnectTimeout,
                        progress: Progress::Connecting,
                    },
                ),
            ]),
        ),
    ]);
    measured.events = vec![played(
        ms(10_010),
        EventKind::LinkCut,
        Acted::Link(Link::new(node_id(1), node_id(3)).expect("two nodes")),
        None,
    )];
    measured.channel = vec![ChannelSecond {
        t: Duration::from_secs(3),
        band: Band::Mesh24,
        busy_pct: percent(30.0),
        control_pct: percent(0.0),
        flood_pct: percent(0.0),
    }];
    assert_eq!(
        samples(&run, &measured),
        [
            Samples::Rate(YesNo(vec![
                (ms(10_000), true),
                (ms(10_020), true),
                (ms(10_040), false)
            ])),
            Samples::Trend(Numbers::Series(vec![
                (ms(10_000), 0.004),
                (ms(10_020), 0.01)
            ])),
            Samples::Trend(Numbers::Series(vec![
                (ms(10_000), 0.0),
                (ms(10_020), 0.006)
            ])),
            Samples::Trend(Numbers::Series(vec![(ms(10_004), 0.026)])),
            Samples::Trend(Numbers::Series(vec![(ms(10_010), 0.026)])),
            Samples::Trend(Numbers::Series(vec![(secs(10.0), 8.0)])),
            Samples::Rate(YesNo(vec![(secs(5.0), true), (secs(20.0), false)])),
            Samples::Trend(Numbers::Series(vec![(secs(5.0), 0.03)])),
            Samples::Trend(Numbers::Series(vec![(secs(3.0), 30.0)])),
        ]
    );
}

impl VerdictError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NoRecords(_) => "verdict-no-records",
            Self::OtherRecords(_) => "verdict-other-records",
        }
    }
}
