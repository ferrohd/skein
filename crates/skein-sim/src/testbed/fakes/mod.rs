// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fakes of the ports, one per port and consumer, as the ports are (ports.rs): each records its
//! calls in the [`CallLog`] they share, so a test sees their order across the ports, when the
//! call's future first runs, as the real port acts only then. The log's [`Rule`]s make some
//! occurrences of a call fail, wait a few turns, take a while or never end, as a refusal, a slow
//! write, a boot or a node's clear that takes seconds, or one that never ends. What a port keeps
//! of its own (the cards' `card_max`, the medium's links, what an earlier run left) is its fake's.
//! What a fake returns for a step to undo is a token of its own, which only it makes.
//!
//! [`Fakes`] is the port set of the fakes; [`FakeUnits`] stands for systemd under the adapters.
//! A fake of a test module's own, whose calls are of a type of its own, records them into a
//! [`Transcript`]. The rest are the tests' fixtures: a run's scenario, its event log, what it
//! logs, work that runs until it is aborted, a runtime whose blocking thread is held, and one whose
//! clock is paused.

use std::future::{self, Future};
use std::path::Path;
use std::time::Duration;

use skein_sim_model::scenario::{Run, Scenario};
use tokio::sync::oneshot;

use super::events::EventLog;
use super::lifecycle::Ports;
pub(super) use super::netlink::testing::{logged, logged_from};
use super::ports::PortSet;

pub(super) use self::call_log::{Call, CallLog, Refused, Rule};
pub(super) use self::containers::{FakeContainers, FakeLeftoverContainers, FakePrepared};
pub(super) use self::links::FakeLinks;
pub(super) use self::medium::{FakeLeftoverMedium, FakeMedium, FakeStarted};
pub(super) use self::namespaces::{FakeLeftoverNamespaces, FakeNamespaces};
pub(super) use self::radar::FakeRadar;
pub(super) use self::radios::{FAKE_CARD_MAX, FakeRadios};
pub(super) use self::recorder::FakeRecorder;
pub(crate) use self::transcript::Transcript;
pub(super) use self::units::FakeUnits;

mod call_log;
mod containers;
mod links;
mod medium;
mod namespaces;
mod radar;
mod radios;
mod recorder;
mod transcript;
mod units;

/// The port set of the fakes.
#[derive(Debug)]
pub(super) enum Fakes {}

impl PortSet for Fakes {
    type Radios = FakeRadios;
    type Namespaces = FakeNamespaces;
    type Links = FakeLinks;
    type Medium = FakeMedium;
    type Containers = FakeContainers;
    type Radar = FakeRadar;
}

/// The fake ports.
pub(super) type FakePorts = Ports<Fakes>;

/// Fake ports whose calls go into `log`.
pub(super) fn ports(log: &CallLog) -> FakePorts {
    Ports {
        radios: FakeRadios::new(log),
        namespaces: FakeNamespaces::new(log),
        links: FakeLinks::new(log),
        medium: FakeMedium::new(log),
        containers: FakeContainers::new(log),
        radar: FakeRadar::new(log),
    }
}

/// The default run of a scenario of `nodes` (`[[nodes]]` tables) in the etsi profile, every node
/// on the ground in the mesh "a" (mesh5 on 132+136), seed 3.
pub(super) fn run(nodes: &str) -> Run {
    let text = format!(
        "name = \"test\"\nduration_s = 600\nseed = 3\n\
         [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"a\"\n\
         {nodes}"
    );
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run()
}

/// A `[[nodes]]` table: node `id` walking at 30–60 km/h without pauses in a 400-m square.
pub(super) fn walker(id: u8) -> String {
    format!(
        "[[nodes]]\nid = {id}\ntrajectory = {{ kind = \"random_waypoint\", pos = [50.0, 0.0], \
         height_m = 1.5, area = {{ min = [0.0, 0.0], max = [400.0, 400.0] }}, \
         speed_kmh = [30.0, 60.0], pause_s = [0.0, 0.0] }}\n"
    )
}

/// An event log on `/dev/null`, for a run that does not look at its rows.
pub(super) fn event_log() -> EventLog {
    EventLog::on_device(Path::new("/dev/null"))
}

/// Work that never ends by itself, so only its task's abort, which drops it, ends it; and the
/// [`Ended`] that sees it gone. A test spawns it where a connection or a watcher would run.
pub(super) fn until_aborted() -> (impl Future<Output = ()> + Send + 'static, Ended) {
    let (ended, gone) = oneshot::channel::<()>();
    let work = async move {
        let _ended = ended;
        future::pending::<()>().await;
    };
    (work, Ended(gone))
}

/// A runtime whose only blocking thread waits until the sender returned is dropped: a blocking task
/// spawned before then, such as a join, waits for it.
pub(super) fn one_blocking_thread_held() -> (tokio::runtime::Runtime, std::sync::mpsc::Sender<()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .expect("a runtime");
    let (hold, released) = std::sync::mpsc::channel::<()>();
    // The first blocking task takes the only thread; the ones after it wait in its queue, in order.
    drop(runtime.spawn_blocking(move || released.recv()));
    (runtime, hold)
}

/// A runtime on a paused clock, as `#[tokio::test(start_paused = true)]` builds one, for a test
/// that runs it inside a closure, as [`logged`] takes one.
pub(super) fn paused_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("a runtime")
}

/// Sees the work of [`until_aborted`] gone: its sender is dropped with it.
#[derive(Debug)]
pub(super) struct Ended(oneshot::Receiver<()>);

impl Ended {
    /// Whether the work is gone within a minute of paused time.
    pub(super) async fn within_a_minute(&mut self) -> bool {
        tokio::time::timeout(Duration::from_secs(60), &mut self.0)
            .await
            .is_ok()
    }
}
