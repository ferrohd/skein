// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the EUDs' announcements: the frame byte by byte, each turn, and the announcer over a
//! fake on a paused clock.

use rstest::rstest;
use skein_common::testing::node_id;
use skein_sim_model::scenario::EudLink;

use super::*;
use crate::testbed::fakes::Transcript;
use crate::testbed::netlink::NetlinkError;

fn eud(id: u8) -> EudVeth {
    EudVeth::new(node_id(id), EudLink::Attached)
}

#[test]
fn an_announcement_is_a_gratuitous_arp_reply_to_ethernets_broadcast_address() {
    let frame = announcement(eud(1).eud_end().address(), eud_address(node_id(1)));
    // Node 1's EUD: 02:73:00:01:00:0f (04 §9), 10.73.1.100 (ADR-110 item 3). RFC 826's layout, a
    // reply (2) whose sender and target are both the EUD (RFC 5944 §4.6).
    let expected: [u8; ANNOUNCEMENT_LEN] = [
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, // Ethernet destination: broadcast
        0x02, 0x73, 0x00, 0x01, 0x00, 0x0f, // Ethernet source: the EUD
        0x08, 0x06, // EtherType: ARP
        0x00, 0x01, // hardware type: Ethernet
        0x08, 0x00, // protocol type: IPv4
        6, 4, // hardware and protocol address lengths
        0x00, 0x02, // operation: reply
        0x02, 0x73, 0x00, 0x01, 0x00, 0x0f, // sender hardware address
        10, 73, 1, 100, // sender protocol address
        0x02, 0x73, 0x00, 0x01, 0x00, 0x0f, // target hardware address
        10, 73, 1, 100, // target protocol address
    ];
    assert_eq!(frame, expected);
}

#[rstest]
#[case::neither_heard_nor_held(Heard::No, Table::Lacks, Turn::Announces(Why::Unknown))]
#[case::held_but_not_heard(Heard::No, Table::Holds, Turn::Announces(Why::Learnt))]
#[case::heard_and_held(Heard::Yes, Table::Holds, Turn::Heard)]
#[case::heard_but_no_longer_held(Heard::Yes, Table::Lacks, Turn::Announces(Why::Unknown))]
#[case::neither_heard_nor_meshed(Heard::No, Table::NoMesh, Turn::Announces(Why::Unknown))]
#[case::heard_but_no_longer_meshed(Heard::Yes, Table::NoMesh, Turn::Announces(Why::Unknown))]
fn an_eud_announces_itself_until_it_did_so_while_its_nodes_table_held_it(
    #[case] heard: Heard,
    #[case] table: Table,
    #[case] expected: Turn,
) {
    assert_eq!(Turn::of(heard, table), expected);
}

// A quiet turn, `Turn::Heard`, has no announcement to come to anything, and keeps the EUD heard:
// the quiet periods of the announcer's tests below.
#[rstest]
#[case::unknown_and_sent(Why::Unknown, Announced::Sent, Heard::No)]
#[case::unknown_and_unplugged(Why::Unknown, Announced::Unplugged, Heard::No)]
#[case::learnt_and_sent(Why::Learnt, Announced::Sent, Heard::Yes)]
#[case::learnt_and_unplugged(Why::Learnt, Announced::Unplugged, Heard::No)]
fn only_an_announcement_sent_after_the_table_held_it_makes_an_eud_heard(
    #[case] why: Why,
    #[case] sent: Announced,
    #[case] expected: Heard,
) {
    assert_eq!(why.heard(sent), expected);
}

/// A call to the fake, in the period it came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Table(u64, NodeId),
    Announce(u64, NodeId),
}

/// A node's table and its EUD's plug, by period from t = 0: what the fake answers.
#[derive(Debug, Clone, Copy)]
struct Script {
    node: NodeId,
    /// Whether the table holds the EUD in a period.
    held: fn(u64) -> bool,
    /// Whether the EUD is plugged in during a period.
    plugged: fn(u64) -> bool,
    /// Whether reading the table fails in a period.
    fails: fn(u64) -> bool,
}

/// Fake announcements: each node's table and plug as its script says, every call recorded.
#[derive(Debug, Clone)]
struct FakeAnnouncements {
    start: Instant,
    scripts: Vec<Script>,
    transcript: Transcript<Call>,
}

impl FakeAnnouncements {
    fn new(start: Instant, scripts: Vec<Script>) -> Self {
        Self {
            start,
            scripts,
            transcript: Transcript::default(),
        }
    }

    /// The period now, from t = 0.
    fn period(&self) -> u64 {
        let elapsed = Instant::now().saturating_duration_since(self.start);
        let periods = elapsed.as_nanos().checked_div(PERIOD.as_nanos());
        u64::try_from(periods.expect("a period")).expect("few periods")
    }

    fn script(&self, node: NodeId) -> Script {
        *self
            .scripts
            .iter()
            .find(|script| script.node == node)
            .expect("a script for every node")
    }
}

impl Announcements for FakeAnnouncements {
    fn table(
        &mut self,
        eud: EudVeth,
    ) -> impl Future<Output = Result<Table, AnnounceProblem>> + Send {
        let period = self.period();
        self.transcript.record(Call::Table(period, eud.node()));
        let script = self.script(eud.node());
        future::ready(if (script.fails)(period) {
            Err(AnnounceProblem::Open {
                node: eud.node(),
                source: OpenError::Netlink(NetlinkError::NoReply),
            })
        } else if (script.held)(period) {
            Ok(Table::Holds)
        } else {
            Ok(Table::Lacks)
        })
    }

    fn announce(
        &mut self,
        eud: EudVeth,
    ) -> impl Future<Output = Result<Announced, AnnounceError>> + Send {
        let period = self.period();
        self.transcript.record(Call::Announce(period, eud.node()));
        future::ready(Ok(if (self.script(eud.node()).plugged)(period) {
            Announced::Sent
        } else {
            Announced::Unplugged
        }))
    }
}

/// The calls of `scripts`' EUDs announced for `periods` periods from t = 0, on a paused clock.
async fn announced(scripts: Vec<Script>, periods: u32) -> Vec<Call> {
    let start = Instant::now();
    let fake = FakeAnnouncements::new(start, scripts.clone());
    let euds = scripts
        .iter()
        .map(|script| eud(script.node.get()))
        .collect();
    // Half a period after the last one's turn.
    let end = PERIOD
        .checked_mul(periods)
        .and_then(|whole| whole.checked_sub(PERIOD.checked_div(2)?))
        .and_then(|run| start.checked_add(run))
        .expect("a short run");
    tokio::select! {
        never = announce(fake.clone(), euds, start) => match never {},
        () = tokio::time::sleep_until(end) => {}
    }
    fake.transcript.calls()
}

/// The periods in which `calls` announced node `id`'s EUD.
fn announcements(calls: &[Call], id: u8) -> Vec<u64> {
    calls
        .iter()
        .filter_map(|call| match *call {
            Call::Announce(period, node) if node.get() == id => Some(period),
            Call::Announce(..) | Call::Table(..) => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn an_eud_announces_itself_each_period_through_batmans_wait_then_once_more() {
    // batman's bridge loop avoidance lets the third announcement (period 2) through; the table
    // holds the EUD from then on (#164).
    let calls = announced(
        vec![Script {
            node: node_id(1),
            held: |period| period >= 3,
            plugged: |_| true,
            fails: |_| false,
        }],
        8,
    )
    .await;
    assert_eq!(announcements(&calls, 1), [0, 1, 2, 3]);
    // The table is read every period, quiet ones too.
    let reads = calls
        .iter()
        .filter(|call| matches!(call, Call::Table(..)))
        .count();
    assert_eq!(reads, 8);
}

#[tokio::test(start_paused = true)]
async fn an_eud_whose_node_forgets_it_announces_itself_again() {
    // A power cycle of node 4 from period 4: its new `bat0` holds no client until period 7.
    let calls = announced(
        vec![Script {
            node: node_id(4),
            held: |period| matches!(period, 1..=3 | 7..),
            plugged: |_| true,
            fails: |_| false,
        }],
        10,
    )
    .await;
    assert_eq!(announcements(&calls, 4), [0, 1, 4, 5, 6, 7]);
}

#[tokio::test(start_paused = true)]
async fn an_unplugged_eud_tries_each_period_and_is_heard_once_plugged_in() {
    // The table held the EUD from earlier traffic, but it was unplugged until period 3.
    let calls = announced(
        vec![Script {
            node: node_id(7),
            held: |_| true,
            plugged: |period| period >= 3,
            fails: |_| false,
        }],
        6,
    )
    .await;
    assert_eq!(announcements(&calls, 7), [0, 1, 2, 3]);
}

#[tokio::test(start_paused = true)]
async fn a_table_that_cannot_be_read_skips_that_eud_for_the_period_alone() {
    let calls = announced(
        vec![
            Script {
                node: node_id(1),
                held: |period| period >= 1,
                plugged: |_| true,
                fails: |period| period == 0,
            },
            Script {
                node: node_id(4),
                held: |period| period >= 1,
                plugged: |_| true,
                fails: |_| false,
            },
        ],
        4,
    )
    .await;
    assert_eq!(announcements(&calls, 1), [1]);
    assert_eq!(announcements(&calls, 4), [0, 1]);
}

#[test]
fn every_problem_has_its_own_kind() {
    let source = || NetlinkError::NoReply;
    let kinds = [
        AnnounceProblem::Open {
            node: node_id(1),
            source: source().into(),
        }
        .kind(),
        AnnounceProblem::Table {
            node: node_id(1),
            source: ScrapeError::Dump(source()),
        }
        .kind(),
        AnnounceProblem::Send {
            node: node_id(1),
            source: NetnsError::NotHeld(Netns::Eud(node_id(1))).into(),
        }
        .kind(),
    ];
    assert_eq!(kinds, ["announce-open", "announce-table", "announce-send"]);
}

#[test]
fn an_announcement_that_cannot_be_sent_names_its_node_and_keeps_the_kernels_errno() {
    let failed = AnnounceError::Send(node_id(4), Errno::ENETUNREACH);
    assert_eq!(failed.to_string(), "node 4's EUD announcing itself");
    let source = std::error::Error::source(&failed).map(ToString::to_string);
    assert_eq!(source, Some(Errno::ENETUNREACH.to_string()));
}
