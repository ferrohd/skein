// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the EUDs' announcements: the frame byte by byte, each turn, and the announcer over a
//! fake on a paused clock.

use std::sync::{Arc, Mutex, PoisonError};

use skein_sim_model::scenario::EudLink;

use super::*;

fn node(id: u8) -> NodeId {
    NodeId::new(id).expect("a node ID")
}

fn eud(id: u8) -> EudVeth {
    EudVeth::new(node(id), EudLink::Attached)
}

#[test]
fn an_announcement_is_a_gratuitous_arp_reply_to_ethernets_broadcast_address() {
    let frame = announcement(eud(1).eud_end().address(), eud_address(node(1)));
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

#[test]
fn an_eud_announces_itself_until_it_did_so_while_its_nodes_table_held_it() {
    for (heard, held, expected) in [
        (Heard::No, false, Turn::Unknown),
        (Heard::No, true, Turn::Learnt),
        (Heard::Yes, true, Turn::Heard),
        (Heard::Yes, false, Turn::Unknown),
    ] {
        assert_eq!(Turn::of(heard, held), expected, "{heard:?}, held {held}");
    }
}

#[test]
fn only_an_announcement_sent_after_the_table_held_it_makes_an_eud_heard() {
    for (turn, sent, expected) in [
        (Turn::Unknown, Some(Announced::Sent), Heard::No),
        (Turn::Unknown, Some(Announced::Unplugged), Heard::No),
        (Turn::Learnt, Some(Announced::Sent), Heard::Yes),
        (Turn::Learnt, Some(Announced::Unplugged), Heard::No),
        (Turn::Heard, None, Heard::Yes),
    ] {
        assert_eq!(turn.heard(sent), expected, "{turn:?}, {sent:?}");
        assert_eq!(turn.announces(), sent.is_some(), "{turn:?}");
    }
}

/// A call to the fake, in the period it came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Holds(u64, NodeId),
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
    calls: Arc<Mutex<Vec<Call>>>,
}

impl FakeAnnouncements {
    fn new(start: Instant, scripts: Vec<Script>) -> Self {
        Self {
            start,
            scripts,
            calls: Arc::new(Mutex::new(Vec::new())),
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

    fn record(&self, call: Call) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }

    fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Announcements for FakeAnnouncements {
    fn holds(
        &mut self,
        eud: EudVeth,
    ) -> impl Future<Output = Result<bool, AnnounceProblem>> + Send {
        let period = self.period();
        self.record(Call::Holds(period, eud.node()));
        let script = self.script(eud.node());
        future::ready(if (script.fails)(period) {
            Err(AnnounceProblem::Open {
                node: eud.node(),
                source: PortError::NoReply,
            })
        } else {
            Ok((script.held)(period))
        })
    }

    fn announce(
        &mut self,
        eud: EudVeth,
    ) -> impl Future<Output = Result<Announced, PortError>> + Send {
        let period = self.period();
        self.record(Call::Announce(period, eud.node()));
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
    fake.calls()
}

/// The periods in which `calls` announced node `id`'s EUD.
fn announcements(calls: &[Call], id: u8) -> Vec<u64> {
    calls
        .iter()
        .filter_map(|call| match *call {
            Call::Announce(period, node) if node.get() == id => Some(period),
            Call::Announce(..) | Call::Holds(..) => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn an_eud_announces_itself_each_period_through_batmans_wait_then_once_more() {
    // batman's bridge loop avoidance lets the third announcement (period 2) through; the table
    // holds the EUD from then on (#164).
    let calls = announced(
        vec![Script {
            node: node(1),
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
        .filter(|call| matches!(call, Call::Holds(..)))
        .count();
    assert_eq!(reads, 8);
}

#[tokio::test(start_paused = true)]
async fn an_eud_whose_node_forgets_it_announces_itself_again() {
    // A power cycle of node 4 from period 4: its new `bat0` holds no client until period 7.
    let calls = announced(
        vec![Script {
            node: node(4),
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
            node: node(7),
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
                node: node(1),
                held: |period| period >= 1,
                plugged: |_| true,
                fails: |period| period == 0,
            },
            Script {
                node: node(4),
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
    let source = || PortError::NoReply;
    let kinds = [
        AnnounceProblem::Open {
            node: node(1),
            source: source(),
        }
        .kind(),
        AnnounceProblem::Table {
            node: node(1),
            source: ScrapeError::Port(source()),
        }
        .kind(),
        AnnounceProblem::Send {
            node: node(1),
            source: source(),
        }
        .kind(),
    ];
    assert_eq!(kinds, ["announce-open", "announce-table", "announce-send"]);
}
