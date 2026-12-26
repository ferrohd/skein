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
//! logs, work that runs until it is aborted, and a runtime whose blocking thread is held.

use std::future::{self, Future};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use skein_sim_model::scenario::{Run, Scenario};
use tokio::sync::oneshot;
use tracing::subscriber::NoSubscriber;
use tracing::{Dispatch, Level};
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt as _;

use super::events::EventLog;
use super::lifecycle::Ports;
use super::lock;
use super::ports::PortSet;

pub(super) use self::call_log::{Call, CallLog, Rule};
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
        .default_run()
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

/// Log lines, written by the subscriber of [`logged`].
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        lock(&self.0).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What `work` logs at warning level and above, each line with the spans it is in, as
/// `skein-sim`'s subscriber writes it: its spans are those of its level, info and above.
pub(super) fn logged(work: impl FnOnce()) -> String {
    logged_from(Level::WARN, work)
}

/// What `work` logs at level `least` and above, as [`logged`] says it.
pub(super) fn logged_from(least: Level, work: impl FnOnce()) -> String {
    let logs = Logs::default();
    let lines = tracing_subscriber::fmt::layer()
        .with_writer({
            let logs = logs.clone();
            move || logs.clone()
        })
        .with_filter(filter_fn(move |line| {
            let least = if line.is_span() { Level::INFO } else { least };
            *line.level() <= least
        }));
    let subscriber = tracing_subscriber::registry().with(lines);
    // tracing keeps whether a callsite is on from when it is first hit, and while a single
    // subscriber is set anywhere, it asks the one of the thread that hits it (tracing-core's
    // `Rebuilder::JustOne`): a callsite another test's thread, which has none, hits first would
    // stay off here too, which libtest's threads do (`cargo test`; nextest runs each test alone).
    // A second subscriber, set while this one is, makes it ask every subscriber set.
    let _second = Dispatch::new(NoSubscriber::default());
    tracing::subscriber::with_default(subscriber, work);
    let bytes = lock(&logs.0);
    String::from_utf8_lossy(&bytes).into_owned()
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
