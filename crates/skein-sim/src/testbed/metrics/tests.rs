// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the sampling, on a paused clock with fake nodes.

use std::sync::{Arc, Mutex, PoisonError};

use skein_common::identity::MacRole;

use super::*;
use crate::testbed::batman::Throughput;
use crate::testbed::csv::Message;

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

/// What a fake node reports, and how.
#[derive(Debug, Clone)]
struct Script {
    /// How long each dump takes.
    takes: Duration,
    /// From when until when, from t = 0, the node is off: it reports nothing.
    off: Option<(Duration, Duration)>,
    /// A dump that fails, by name.
    failing: Option<&'static str>,
}

/// Fake nodes: node N has a route and a neighbour (node N+1, through itself) and a mesh24
/// interface on 2412 MHz with that station.
#[derive(Debug, Clone)]
struct FakeStates {
    script: Script,
    start: Instant,
    refuses: Option<NodeId>,
    opened: Arc<Mutex<Vec<NodeId>>>,
}

#[derive(Debug)]
struct FakeState {
    node: NodeId,
    script: Script,
    start: Instant,
}

impl NodeStates for FakeStates {
    type State = FakeState;

    fn open(&self, node: NodeId) -> impl Future<Output = Result<FakeState, PortError>> + Send {
        self.opened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(node);
        future::ready(if self.refuses == Some(node) {
            Err(PortError::NoReply)
        } else {
            Ok(FakeState {
                node,
                script: self.script.clone(),
                start: self.start,
            })
        })
    }
}

impl FakeState {
    /// Waits as long as a dump takes; then whether the node is on, or the dump fails.
    async fn dump(&self, name: &'static str) -> Result<bool, ScrapeError> {
        tokio::time::sleep(self.script.takes).await;
        if self.script.failing == Some(name) {
            return Err(ScrapeError::Port(PortError::NoReply));
        }
        let now = Instant::now().saturating_duration_since(self.start);
        Ok(self
            .script
            .off
            .is_none_or(|(from, until)| now < from || now >= until))
    }

    fn peer(&self, role: MacRole) -> MacAddress {
        NodeId::new(self.node.get().saturating_add(1))
            .expect("a node ID")
            .mac(role)
    }
}

impl NodeState for FakeState {
    async fn routes(&mut self) -> Result<Vec<Route>, ScrapeError> {
        let on = self.dump("routes").await?;
        Ok(on
            .then(|| Route {
                originator: self.peer(MacRole::Mesh24),
                next_hop: self.peer(MacRole::Mesh24),
                band: Band::Mesh24,
                throughput: Throughput::from_kbps(52_000),
                last_seen: Duration::from_millis(300),
            })
            .into_iter()
            .collect())
    }

    async fn neighbours(&mut self) -> Result<Vec<Neighbour>, ScrapeError> {
        let on = self.dump("neighbours").await?;
        Ok(on
            .then(|| Neighbour {
                address: self.peer(MacRole::Mesh24),
                band: Band::Mesh24,
                throughput: Throughput::from_kbps(52_000),
                last_seen: Duration::from_millis(100),
            })
            .into_iter()
            .collect())
    }

    async fn interfaces(&mut self) -> Result<Vec<Interface>, ScrapeError> {
        let on = self.dump("interfaces").await?;
        let channel = Channel {
            frequency_mhz: 2412,
            width: Width::Mhz(40),
            center1_mhz: Some(2422),
        };
        Ok(on
            .then(|| Interface::new(Band::Mesh24, 3, Some(channel)))
            .into_iter()
            .collect())
    }

    async fn stations(&mut self, interface: Interface) -> Result<Vec<Station>, ScrapeError> {
        let on = self.dump("stations").await?;
        assert_eq!(interface.index(), 3, "the interface the dump found");
        Ok(on
            .then(|| Station {
                address: self.peer(MacRole::Mesh24),
                plink: Some(Plink::Established),
                signal_dbm: Some(-61),
                signal_avg_dbm: Some(-62),
                expected_kbps: Some(52_000),
                tx_bitrate: Some(1440),
                rx_bitrate: Some(1300),
                inactive: Some(Duration::from_millis(40)),
                tx_packets: Some(10),
                tx_retries: Some(1),
                tx_failed: Some(0),
                rx_packets: Some(12),
            })
            .into_iter()
            .collect())
    }
}

/// What a watch handed the writer: each row with its file's name and its time, and the flushes.
#[derive(Debug, Default)]
struct Watched {
    rows: Vec<(&'static str, NodeId, Duration)>,
    flushes: usize,
}

fn named(row: &MetricRow) -> (&'static str, NodeId, Duration) {
    match *row {
        MetricRow::Route { t, node, .. } => ("route", node, t),
        MetricRow::Neighbour { t, node, .. } => ("neighbour", node, t),
        MetricRow::Station { t, node, .. } => ("station", node, t),
        MetricRow::Interface { t, node, .. } => ("interface", node, t),
    }
}

/// Watches `nodes` with `script` for `time` from now, the run's t = 0.
async fn watch_for(
    nodes: &[NodeId],
    script: Script,
    refuses: Option<NodeId>,
    time: Duration,
) -> (Watched, Option<MetricsError>) {
    let (rows, mut receiver) = Rows::channel();
    let collected = tokio::spawn(async move {
        let mut watched = Watched::default();
        while let Some(message) = receiver.recv().await {
            match message {
                Message::Row(_, row) => watched.rows.push(named(&row)),
                Message::Flush => watched.flushes = watched.flushes.saturating_add(1),
            }
        }
        watched
    });
    let start = Instant::now();
    let states = FakeStates {
        script,
        start,
        refuses,
        opened: Arc::default(),
    };
    let ended = tokio::select! {
        error = watch(nodes, &states, &rows, start) => Some(error),
        () = tokio::time::sleep(time) => None,
    };
    drop(rows);
    (collected.await.expect("collected"), ended)
}

fn quick() -> Script {
    Script {
        takes: Duration::from_millis(100),
        off: None,
        failing: None,
    }
}

#[tokio::test(start_paused = true)]
async fn every_node_is_sampled_at_t_0_and_each_second_each_row_at_the_time_its_dump_answered() {
    let (watched, ended) = watch_for(&[node(1), node(4)], quick(), None, secs(2.5)).await;
    assert!(ended.is_none(), "{ended:?}");
    assert_eq!(
        watched.flushes, 3,
        "after each of the samples at 0, 1 and 2 s"
    );
    for n in [node(1), node(4)] {
        let of_node: Vec<(&str, Duration)> = watched
            .rows
            .iter()
            .filter(|(_, at, _)| *at == n)
            .map(|&(name, _, t)| (name, t))
            .collect();
        let mut expected = Vec::new();
        for second in [0.0, 1.0, 2.0] {
            // Each dump takes 0.1 s: routes, neighbours, interfaces, then the interface's stations.
            expected.extend([
                ("route", secs(second + 0.1)),
                ("neighbour", secs(second + 0.2)),
                ("interface", secs(second + 0.3)),
                ("station", secs(second + 0.4)),
            ]);
        }
        assert_eq!(of_node, expected, "node {n}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_node_that_is_off_gives_no_rows_and_comes_back_when_it_is_on() {
    let script = Script {
        off: Some((secs(0.95), secs(2.95))),
        ..quick()
    };
    let (watched, ended) = watch_for(&[node(1)], script, None, secs(3.5)).await;
    assert!(ended.is_none(), "{ended:?}");
    let seconds: Vec<u64> = watched
        .rows
        .iter()
        .filter(|row| row.0 == "route")
        .map(|row| row.2.as_secs())
        .collect();
    assert_eq!(
        seconds,
        [0, 3],
        "off from 0.95 s to 2.95 s: nothing at 1 or 2 s"
    );
}

#[tokio::test(start_paused = true)]
async fn a_dump_that_fails_is_skipped_and_the_others_go_on() {
    let script = Script {
        failing: Some("neighbours"),
        ..quick()
    };
    let (watched, ended) = watch_for(&[node(1)], script, None, secs(1.5)).await;
    assert!(
        ended.is_none(),
        "a failed dump does not end the run: {ended:?}"
    );
    let names: Vec<&str> = watched.rows.iter().map(|row| row.0).collect();
    assert_eq!(
        names,
        [
            "route",
            "interface",
            "station",
            "route",
            "interface",
            "station"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_node_whose_state_cannot_be_opened_ends_the_metrics() {
    let (watched, ended) = watch_for(&[node(1), node(4)], quick(), Some(node(4)), secs(5.0)).await;
    assert!(
        matches!(ended, Some(MetricsError::Open { node: n, .. }) if n == node(4)),
        "{ended:?}"
    );
    assert_eq!(watched.rows, [], "nothing sampled");
}

#[test]
fn failures_are_counted_by_kind_and_cleared_each_minute() {
    let mut failures = Failures::default();
    let reply = || ScrapeError::Port(PortError::NoReply);
    let batman = || ScrapeError::Batman(BatmanError::Interface(UnknownName::of::<Band>("eth0")));
    failures.add(vec![reply(), reply(), batman()]);
    for _ in 1..FAILURES_LOGGED_EVERY {
        failures.tick();
    }
    let counts: Vec<(&str, u64)> = failures
        .by_kind
        .iter()
        .map(|(kind, (count, _))| (*kind, *count))
        .collect();
    assert_eq!(counts, [("batman-interface-unknown", 1), ("no-reply", 2)]);
    failures.tick();
    assert!(
        failures.by_kind.is_empty() && failures.samples == 0,
        "{failures:?}"
    );
}

#[test]
fn every_peer_link_state_is_read_by_its_iw_name_and_written_with_it() {
    skein_common::name::assert_text_forms::<Plink>(&[
        "LISTEN", "OPN_SNT", "OPN_RCVD", "CNF_RCVD", "ESTAB", "HOLDING", "BLOCKED",
    ]);
}

#[test]
fn a_width_is_written_as_iw_would_read_it() {
    for (width, text) in [
        (Width::NoHt20, "20-noht"),
        (Width::Mhz(40), "40"),
        (Width::Mhz80Plus80, "80+80"),
    ] {
        assert_eq!(width.to_string(), text);
    }
}
