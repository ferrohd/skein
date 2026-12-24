// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fakes of the ports: they record every call, in order, in one log they share, and fail the calls
//! they are told to, each with the time it came (tokio's clock, paused in the tests that need it).
//! The containers' fake, and the radios' and links' for the calls a power event makes, record a
//! call when its future first runs, as the real port acts only then: of containers booted
//! together, those not waited for record nothing; and they can hold a call back for a few turns,
//! for a time, or for ever, as a slow write, a boot or a node's clear that takes seconds, or one
//! that never ends.
//! What a fake returns for a step to undo is a token of its own, which only it makes. [`FakeUnits`]
//! stands for systemd under the adapters.

use std::future::{self, Future, ready};
use std::io;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::identity::NodeId;
use skein_common::name::UnknownName;
use skein_common::regulatory::Khz;
use skein_common::tx_power::TxLevel;
use skein_sim_model::scenario::{ImageConfig, Run, Scenario};
use tokio::time::Instant;

use super::events::{EventLog, PlayError};
use super::lifecycle::Ports;
use super::netns::NetnsFd;
use super::plan::{EudVeth, LinkState, Netns, NodeContainer, Radio, VethEnd};
use super::ports::{
    Air, Containers, Links, Medium, MediumAlarm, MediumLeftover, MediumWatch, Namespaces,
    PortError, Radar, Radios,
};
use super::recorder::{self, Recording};
use super::systemd::{ActiveState, Job, JobResult, SystemdError, Unit, Units};
use super::traffic::TrafficError;
use super::wmediumd::WmediumdConfig;
use super::wserver::SnrUpdate;

/// The node image's configuration of the tests: `skein-common`'s fixtures.
pub(super) fn image() -> ImageConfig {
    ImageConfig::new(DEFAULTS_TOML.to_owned(), PROFILES_JSON.to_owned())
}

/// The default run of a scenario of `nodes` (`[[nodes]]` tables) in the etsi profile, every node
/// on the ground in the mesh "a" (mesh5 on 132+136), seed 3.
pub(super) fn run(nodes: &str) -> Run {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("scenario.toml");
    std::fs::write(
        &path,
        format!(
            "name = \"test\"\nduration_s = 600\nseed = 3\n\
             [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"a\"\n\
             {nodes}"
        ),
    )
    .expect("the scenario");
    Scenario::load(&path).expect("valid").default_run()
}

/// A `[[nodes]]` table: node `id` standing at (`x`, 0), 1.5 m up.
pub(super) fn still(id: u8, x: f64) -> String {
    format!(
        "[[nodes]]\nid = {id}\ntrajectory = {{ kind = \"static\", pos = [{x:?}, 0.0], height_m = 1.5 }}\n"
    )
}

/// A `[[nodes]]` table: node `id` walking at 30–60 km/h without pauses in a 400-m square.
pub(super) fn walker(id: u8) -> String {
    format!(
        "[[nodes]]\nid = {id}\ntrajectory = {{ kind = \"random_waypoint\", pos = [50.0, 0.0], \
         height_m = 1.5, area = {{ min = [0.0, 0.0], max = [400.0, 400.0] }}, \
         speed_kmh = [30.0, 60.0], pause_s = [0.0, 0.0] }}\n"
    )
}

/// How many times a slow call lets the others run before it completes.
const SLOW_YIELDS: usize = 3;

/// A call to a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Call {
    AddNamespace(Netns),
    DeleteNamespace(Netns),
    ListNamespaces,
    CreateRadio(Radio),
    ReadCardMax(Radio, Khz),
    MoveRadio(Radio, Netns),
    DestroyRadios,
    AddEudLink(NodeId),
    /// With the number of stations of the configuration.
    StartMedium(usize),
    /// With the number of directions set.
    SetLinks(usize),
    StopMedium,
    CleanMedium,
    PrepareContainer(NodeId),
    BootContainer(NodeId),
    RemoveContainer(NodeId),
    ListContainers,
    /// A veth end brought up or down, in the namespace given.
    SetLinkState(Netns, LinkState),
    SimulateRadar(Radio),
    /// A node's radios destroyed.
    DestroyNodeRadios(NodeId),
    /// A node's namespace cleared, with the state of the EUD port it kept, if it has one.
    ClearNode(Netns, Option<LinkState>),
    ShutDownContainer(NodeId),
    CrashContainer(NodeId),
    /// The run's recorder started.
    StartRecording,
    /// The run's recorder stopped.
    StopRecording,
}

/// The log of the calls with their times, the calls that fail, those held back, and the alarm of
/// the medium started last.
#[derive(Debug, Clone, Default)]
pub(super) struct Recorder {
    calls: Arc<Mutex<Vec<(Instant, Call)>>>,
    failing: Arc<Vec<Call>>,
    slow: Arc<Vec<Call>>,
    pending: Arc<Vec<Call>>,
    /// The calls that take a while, and how long, once the clock is past the time they were
    /// given.
    lasting: Arc<Vec<(Call, Duration)>>,
    lasting_after: Option<Instant>,
    alarm: Arc<Mutex<Option<MediumAlarm>>>,
    /// How many link sets the medium takes before it refuses every other.
    sets_taken: Option<usize>,
    /// What every radio's card allows; [`FAKE_CARD_MAX`] if not given.
    card_max: Option<TxLevel>,
    /// Every update the medium took, in order.
    updates: Arc<Mutex<Vec<SnrUpdate>>>,
}

impl Recorder {
    /// A recorder whose `failing` calls fail.
    pub(super) fn failing(failing: impl IntoIterator<Item = Call>) -> Self {
        Self {
            failing: Arc::new(failing.into_iter().collect()),
            ..Self::default()
        }
    }

    /// The same, whose `slow` calls let the others run a few times before they are made, and
    /// whose `pending` calls never end once made.
    pub(super) fn holding_back(
        self,
        slow: impl IntoIterator<Item = Call>,
        pending: impl IntoIterator<Item = Call>,
    ) -> Self {
        Self {
            slow: Arc::new(slow.into_iter().collect()),
            pending: Arc::new(pending.into_iter().collect()),
            ..self
        }
    }

    /// The same, whose `lasting` calls made from now on take their time once made; on a paused
    /// clock, a setup made at once, now, is not held up.
    pub(super) fn lasting(self, lasting: impl IntoIterator<Item = (Call, Duration)>) -> Self {
        Self {
            lasting: Arc::new(lasting.into_iter().collect()),
            lasting_after: Some(Instant::now()),
            ..self
        }
    }

    /// The same, whose medium takes `sets` link sets and refuses the others, as a wmediumd that
    /// lost its stations would.
    pub(super) fn refusing_sets_after(self, sets: usize) -> Self {
        Self {
            sets_taken: Some(sets),
            ..self
        }
    }

    /// The same, whose radios' cards allow `level`.
    pub(super) fn with_card_max(self, level: TxLevel) -> Self {
        Self {
            card_max: Some(level),
            ..self
        }
    }

    /// Every update the medium took, in order.
    pub(super) fn updates(&self) -> Vec<SnrUpdate> {
        self.updates
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The medium stops by itself, as a killed wmediumd does.
    pub(super) fn stop_medium(&self) {
        if let Some(alarm) = self
            .alarm
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            alarm.ring();
        }
    }

    /// The calls so far.
    pub(super) fn calls(&self) -> Vec<Call> {
        self.timed_calls()
            .into_iter()
            .map(|(_, call)| call)
            .collect()
    }

    /// The calls so far, each with the time it came.
    pub(super) fn timed_calls(&self) -> Vec<(Instant, Call)> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, call: Call) -> Result<(), PortError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((Instant::now(), call));
        if self.failing.contains(&call) {
            return Err(PortError::Refused(io::Error::other(format!(
                "{call:?} fails"
            ))));
        }
        Ok(())
    }

    /// Records `call` when the future runs: after a few turns if it is slow; then it takes its
    /// time if it lasts, and never ends if it is pending.
    fn lazily(&self, call: Call) -> impl Future<Output = Result<(), PortError>> + Send + use<> {
        let recorder = self.clone();
        async move {
            if recorder.slow.contains(&call) {
                for _ in 0..SLOW_YIELDS {
                    tokio::task::yield_now().await;
                }
            }
            let result = recorder.record(call);
            let lasts = recorder.lasting.iter().find(|(c, _)| *c == call);
            let after = recorder.lasting_after.is_some_and(|t| Instant::now() > t);
            if let Some(&(_, time)) = lasts.filter(|_| after) {
                tokio::time::sleep(time).await;
            }
            if recorder.pending.contains(&call) {
                future::pending::<()>().await;
            }
            result
        }
    }
}

/// Fake hwsim.
#[derive(Debug)]
pub(super) struct FakeRadios {
    recorder: Recorder,
}

/// A radio [`FakeRadios`] created.
#[derive(Debug)]
pub(super) struct FakeRadio(Radio);

impl Radios for FakeRadios {
    type Created = FakeRadio;

    fn create(&self, radio: Radio) -> impl Future<Output = Result<FakeRadio, PortError>> + Send {
        let recorded = self.recorder.lazily(Call::CreateRadio(radio));
        async move { recorded.await.map(|()| FakeRadio(radio)) }
    }

    /// Every card allows what the recorder says, [`FAKE_CARD_MAX`] by default.
    fn card_max(
        &self,
        radio: &FakeRadio,
        frequency: Khz,
    ) -> impl Future<Output = Result<TxLevel, PortError>> + Send {
        let level = self.recorder.card_max.unwrap_or(FAKE_CARD_MAX);
        ready(
            self.recorder
                .record(Call::ReadCardMax(radio.0, frequency))
                .map(|()| level),
        )
    }

    fn move_to(
        &self,
        radio: FakeRadio,
        into: &NetnsFd,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.recorder.lazily(Call::MoveRadio(radio.0, into.netns()))
    }

    fn destroy(&self, node: NodeId) -> impl Future<Output = Result<(), PortError>> + Send {
        self.recorder.lazily(Call::DestroyNodeRadios(node))
    }

    fn destroy_all(self) -> impl Future<Output = Result<(), PortError>> + Send {
        ready(self.recorder.record(Call::DestroyRadios))
    }
}

/// Fake namespace files: `list` finds `existing`. Its namespaces are held open as `/dev/null`.
#[derive(Debug)]
pub(super) struct FakeNamespaces {
    recorder: Recorder,
    existing: Vec<Netns>,
}

impl FakeNamespaces {
    pub(super) fn new(recorder: &Recorder, existing: Vec<Netns>) -> Self {
        Self {
            recorder: recorder.clone(),
            existing,
        }
    }
}

impl Namespaces for FakeNamespaces {
    fn add(&mut self, netns: Netns) -> impl Future<Output = Result<NetnsFd, PortError>> + Send {
        ready(
            self.recorder
                .record(Call::AddNamespace(netns))
                .map(|()| NetnsFd::fake(netns)),
        )
    }

    fn delete(&mut self, netns: NetnsFd) -> impl Future<Output = Result<(), PortError>> + Send {
        ready(self.recorder.record(Call::DeleteNamespace(netns.netns())))
    }

    fn list(&mut self) -> impl Future<Output = Result<Vec<Netns>, PortError>> + Send {
        let existing = self.existing.clone();
        ready(
            self.recorder
                .record(Call::ListNamespaces)
                .map(|()| existing),
        )
    }

    fn delete_leftover(
        &mut self,
        netns: Netns,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        ready(self.recorder.record(Call::DeleteNamespace(netns)))
    }
}

/// Fake rtnetlink.
#[derive(Debug)]
pub(super) struct FakeLinks {
    recorder: Recorder,
}

impl Links for FakeLinks {
    fn add_eud_link(
        &self,
        link: EudVeth,
        node: &NetnsFd,
        eud: &NetnsFd,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        assert_eq!(
            (node.netns(), eud.netns()),
            (link.node_end().netns(), link.eud_end().netns()),
            "each end goes into its own namespace"
        );
        ready(self.recorder.record(Call::AddEudLink(link.node())))
    }

    fn set_state(
        &self,
        end: VethEnd,
        netns: &NetnsFd,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        assert_eq!(
            netns.netns(),
            end.netns(),
            "an end is set in its own namespace"
        );
        ready(
            self.recorder
                .record(Call::SetLinkState(end.netns(), end.state())),
        )
    }

    fn clear_node(
        &self,
        node: &NetnsFd,
        eud: Option<VethEnd>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        if let Some(end) = eud {
            assert_eq!(
                (end.netns(), end.state()),
                (node.netns(), LinkState::Down),
                "the node's EUD port is kept, down"
            );
        }
        self.recorder
            .lazily(Call::ClearNode(node.netns(), eud.map(VethEnd::state)))
    }
}

/// Fake debugfs.
#[derive(Debug)]
pub(super) struct FakeRadar {
    recorder: Recorder,
}

impl Radar for FakeRadar {
    fn simulate_radar(
        &mut self,
        radio: Radio,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        ready(self.recorder.record(Call::SimulateRadar(radio)))
    }
}

/// Fake wmediumd: `clean` finds `leftover`.
#[derive(Debug)]
pub(super) struct FakeMedium {
    recorder: Recorder,
    leftover: MediumLeftover,
}

/// What every radio's card allows: simhost's regdb on mesh24, 20 dBm.
pub(super) const FAKE_CARD_MAX: TxLevel = TxLevel::from_dbm(20);

/// A medium [`FakeMedium`] started.
#[derive(Debug)]
pub(super) struct FakeStarted(Recorder);

impl Air for FakeStarted {
    fn set(&mut self, updates: &[SnrUpdate]) -> impl Future<Output = Result<(), PortError>> + Send {
        let earlier = self
            .0
            .calls()
            .iter()
            .filter(|call| matches!(call, Call::SetLinks(_)))
            .count();
        let recorded = self.0.record(Call::SetLinks(updates.len()));
        let refused = self.0.sets_taken.is_some_and(|taken| earlier >= taken);
        ready(recorded.and_then(|()| {
            if refused {
                Err(PortError::Refused(io::Error::other(
                    "wmediumd refuses the set",
                )))
            } else {
                self.0
                    .updates
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend_from_slice(updates);
                Ok(())
            }
        }))
    }
}

impl FakeMedium {
    pub(super) fn new(recorder: &Recorder, leftover: MediumLeftover) -> Self {
        Self {
            recorder: recorder.clone(),
            leftover,
        }
    }
}

impl Medium for FakeMedium {
    type Started = FakeStarted;

    fn start(
        &mut self,
        config: &WmediumdConfig,
    ) -> impl Future<Output = Result<(FakeStarted, MediumWatch), PortError>> + Send {
        let started = self
            .recorder
            .record(Call::StartMedium(config.stations().count()));
        ready(started.map(|()| {
            let (alarm, watch) = MediumWatch::new();
            *self
                .recorder
                .alarm
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(alarm);
            (FakeStarted(self.recorder.clone()), watch)
        }))
    }

    fn stop(&mut self, _: FakeStarted) -> impl Future<Output = Result<(), PortError>> + Send {
        ready(self.recorder.record(Call::StopMedium))
    }

    fn clean(&mut self) -> impl Future<Output = Result<MediumLeftover, PortError>> + Send {
        let leftover = self.leftover;
        ready(self.recorder.record(Call::CleanMedium).map(|()| leftover))
    }
}

/// Fake containers: `list` finds `existing`.
#[derive(Debug)]
pub(super) struct FakeContainers {
    recorder: Recorder,
    existing: Vec<NodeId>,
}

/// A container [`FakeContainers`] prepared.
#[derive(Debug)]
pub(super) struct FakePrepared(NodeId);

impl FakePrepared {
    /// Node `node`'s container, as if prepared.
    pub(super) const fn new(node: NodeId) -> Self {
        Self(node)
    }
}

impl FakeContainers {
    pub(super) fn new(recorder: &Recorder, existing: Vec<NodeId>) -> Self {
        Self {
            recorder: recorder.clone(),
            existing,
        }
    }
}

impl Containers for FakeContainers {
    type Prepared = FakePrepared;

    fn prepare(
        &self,
        container: NodeContainer<'_>,
    ) -> impl Future<Output = Result<FakePrepared, PortError>> + Send {
        let node = container.node();
        let recorded = self.recorder.lazily(Call::PrepareContainer(node));
        async move { recorded.await.map(|()| FakePrepared(node)) }
    }

    fn boot(&self, container: &FakePrepared) -> impl Future<Output = Result<(), PortError>> + Send {
        self.recorder.lazily(Call::BootContainer(container.0))
    }

    fn shut_down(
        &self,
        container: &FakePrepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.recorder.lazily(Call::ShutDownContainer(container.0))
    }

    fn crash(
        &self,
        container: &FakePrepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.recorder.lazily(Call::CrashContainer(container.0))
    }

    fn remove(
        &self,
        container: FakePrepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.recorder.lazily(Call::RemoveContainer(container.0))
    }

    fn list(&self) -> impl Future<Output = Result<Vec<NodeId>, PortError>> + Send {
        let existing = self.existing.clone();
        ready(
            self.recorder
                .record(Call::ListContainers)
                .map(|()| existing),
        )
    }

    fn remove_leftover(&self, node: NodeId) -> impl Future<Output = Result<(), PortError>> + Send {
        self.recorder.lazily(Call::RemoveContainer(node))
    }
}

/// A fake recorder: it records its start and its stop, takes `starts_in` to start, and fails
/// `fails_after` its start if told to.
#[derive(Debug)]
pub(super) struct FakeRecorder {
    recorder: Recorder,
    starts_in: Option<Duration>,
    fails_after: Option<Duration>,
}

impl FakeRecorder {
    /// The same, which fails `after` its start.
    pub(super) fn failing_after(self, after: Duration) -> Self {
        Self {
            fails_after: Some(after),
            ..self
        }
    }

    /// The same, whose start takes `took`, as threads and files that take a while to make.
    pub(super) fn slow_to_start(self, took: Duration) -> Self {
        Self {
            starts_in: Some(took),
            ..self
        }
    }
}

/// A recording [`FakeRecorder`] started.
#[derive(Debug)]
pub(super) struct FakeRecording {
    recorder: Recorder,
    fails_at: Option<Instant>,
}

/// What a fake recording fails with.
fn recording_failed() -> PlayError {
    PlayError::Traffic(TrafficError::WriterGone)
}

impl recorder::Recorder for FakeRecorder {
    type Recording = FakeRecording;

    fn start(
        &mut self,
        start: Instant,
    ) -> impl Future<Output = Result<FakeRecording, PlayError>> + Send {
        let started = self
            .recorder
            .record(Call::StartRecording)
            .map(|()| FakeRecording {
                recorder: self.recorder.clone(),
                fails_at: self.fails_after.and_then(|after| start.checked_add(after)),
            })
            .map_err(|_refused| recording_failed());
        let starts_in = self.starts_in;
        async move {
            if let Some(took) = starts_in {
                tokio::time::sleep(took).await;
            }
            started
        }
    }
}

impl Recording for FakeRecording {
    async fn failed(&mut self) -> PlayError {
        match self.fails_at {
            Some(at) => {
                tokio::time::sleep_until(at).await;
                recording_failed()
            }
            None => future::pending().await,
        }
    }

    fn stop(self) -> impl Future<Output = Result<(), PlayError>> + Send {
        ready(
            self.recorder
                .record(Call::StopRecording)
                .map_err(|_refused| recording_failed()),
        )
    }
}

/// A fake recorder recording into `recorder`.
pub(super) fn fake_recorder(recorder: &Recorder) -> FakeRecorder {
    FakeRecorder {
        recorder: recorder.clone(),
        starts_in: None,
        fails_after: None,
    }
}

/// An event log whose rows go nowhere, for a run that does not look at them; its reader runs until
/// the log is closed.
pub(super) fn event_log() -> EventLog {
    let (log, mut rows) = EventLog::channel();
    tokio::spawn(async move { while rows.recv().await.is_some() {} });
    log
}

/// The fake ports.
pub(super) type FakePorts =
    Ports<FakeRadios, FakeNamespaces, FakeLinks, FakeMedium, FakeContainers, FakeRadar>;

/// Fake ports recording into `recorder`.
pub(super) fn ports(recorder: &Recorder) -> FakePorts {
    Ports {
        radios: FakeRadios {
            recorder: recorder.clone(),
        },
        namespaces: FakeNamespaces::new(recorder, Vec::new()),
        links: FakeLinks {
            recorder: recorder.clone(),
        },
        medium: FakeMedium::new(recorder, MediumLeftover::Nothing),
        containers: FakeContainers::new(recorder, Vec::new()),
        radar: FakeRadar {
            recorder: recorder.clone(),
        },
    }
}

/// Each call to systemd's units, and which watched files existed when it was made.
pub(super) type Seen = Vec<(UnitCall, Vec<bool>)>;

/// A call to systemd's units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitCall {
    Start(Unit),
    Stop(Unit),
    State(Unit),
    KillContainer(NodeId),
    ResetFailed(Unit),
}

/// Fake systemd: it records every call with which of its `watched` files existed when the call was
/// made, answers `state` with `state`, and fails the calls it is told to. A start of wmediumd
/// listens on its socket, as wmediumd's readiness does (ADR-096).
#[derive(Debug, Clone)]
pub(super) struct FakeUnits {
    log: Arc<Mutex<Seen>>,
    watched: Arc<Vec<PathBuf>>,
    state: ActiveState,
    failing: Arc<Vec<UnitCall>>,
    socket: Option<PathBuf>,
    listener: Arc<Mutex<Option<UnixListener>>>,
}

impl FakeUnits {
    /// Units in `state`, recording whether each of `watched` exists at each call.
    pub(super) fn new(state: ActiveState, watched: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            log: Arc::default(),
            watched: Arc::new(watched.into_iter().collect()),
            state,
            failing: Arc::default(),
            socket: None,
            listener: Arc::default(),
        }
    }

    /// The same, whose `failing` calls fail.
    pub(super) fn failing(self, failing: impl IntoIterator<Item = UnitCall>) -> Self {
        Self {
            failing: Arc::new(failing.into_iter().collect()),
            ..self
        }
    }

    /// The same, whose wmediumd listens on `socket` once started.
    pub(super) fn listening_on(self, socket: &Path) -> Self {
        Self {
            socket: Some(socket.to_owned()),
            ..self
        }
    }

    /// The calls so far, and which watched files existed at each.
    pub(super) fn seen(&self) -> Seen {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The calls so far.
    pub(super) fn calls(&self) -> Vec<UnitCall> {
        self.seen().into_iter().map(|(call, _)| call).collect()
    }

    /// The listener of wmediumd's socket, once a start made it.
    pub(super) fn listener(&self) -> Option<UnixListener> {
        self.listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn record(&self, call: UnitCall) -> Result<(), SystemdError> {
        let existing = self.watched.iter().map(|path| path.exists()).collect();
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((call, existing));
        if !self.failing.contains(&call) {
            return Ok(());
        }
        Err(match call {
            UnitCall::Start(unit) => failed(Job::Start, unit),
            UnitCall::Stop(unit) => failed(Job::Stop, unit),
            UnitCall::State(unit) => SystemdError::UnknownState {
                unit,
                source: UnknownName::of::<ActiveState>("broken"),
            },
            UnitCall::KillContainer(_) | UnitCall::ResetFailed(_) => {
                SystemdError::Bus(zbus::Error::Failure(format!("{call:?} fails")))
            }
        })
    }
}

/// A job that failed.
fn failed(job: Job, unit: Unit) -> SystemdError {
    SystemdError::Job {
        job,
        unit,
        result: JobResult::Failed,
        unit_result: Some("exit-code".to_owned()),
    }
}

impl Units for FakeUnits {
    fn start(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        let started = self.record(UnitCall::Start(unit));
        if let (Ok(()), Unit::Wmediumd, Some(socket)) = (&started, unit, &self.socket) {
            let listener = UnixListener::bind(socket).expect("wmediumd's socket");
            *self.listener.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
        }
        ready(started)
    }

    fn stop(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        ready(self.record(UnitCall::Stop(unit)))
    }

    fn state(&self, unit: Unit) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send {
        let state = self.state;
        ready(self.record(UnitCall::State(unit)).map(|()| state))
    }

    fn kill_container(
        &self,
        node: NodeId,
    ) -> impl Future<Output = Result<(), SystemdError>> + Send {
        ready(self.record(UnitCall::KillContainer(node)))
    }

    fn reset_failed(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        ready(self.record(UnitCall::ResetFailed(unit)))
    }
}

/// Log lines, written by the subscriber of [`logged`].
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What `work` logs at warning level and above.
pub(super) fn logged(work: impl FnOnce()) -> String {
    let logs = Logs::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer({
            let logs = logs.clone();
            move || logs.clone()
        })
        .finish();
    tracing::subscriber::with_default(subscriber, work);
    let bytes = logs.0.lock().unwrap_or_else(PoisonError::into_inner);
    String::from_utf8_lossy(&bytes).into_owned()
}
