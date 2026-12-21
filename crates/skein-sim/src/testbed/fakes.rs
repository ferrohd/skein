// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fakes of the ports: they record every call, in order, in one log they share, and fail the calls
//! they are told to. The containers' fake records a call when its future first runs, as the real
//! port acts only then: of containers booted together, those not waited for record nothing. What
//! a fake returns for a step to undo is a token of its own, which only it makes.

use std::future::{Future, ready};
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use skein_common::config::NodeId;

use super::lifecycle::Ports;
use super::netns::NetnsFd;
use super::plan::{EudVeth, Netns, NodeContainer, Radio};
use super::ports::{
    Containers, Links, Medium, MediumAlarm, MediumLeftover, MediumWatch, Namespaces, PortError,
    Radios,
};
use super::wmediumd::WmediumdConfig;

/// A call to a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Call {
    AddNamespace(Netns),
    DeleteNamespace(Netns),
    ListNamespaces,
    CreateRadio(Radio),
    MoveRadio(Radio, Netns),
    DestroyRadios,
    AddEudLink(NodeId),
    /// With the number of stations of the configuration.
    StartMedium(usize),
    StopMedium,
    CleanMedium,
    PrepareContainer(NodeId),
    BootContainer(NodeId),
    RemoveContainer(NodeId),
    ListContainers,
}

/// The log of the calls, the calls that fail, and the alarm of the medium started last.
#[derive(Debug, Clone, Default)]
pub(super) struct Recorder {
    calls: Arc<Mutex<Vec<Call>>>,
    failing: Arc<Vec<Call>>,
    alarm: Arc<Mutex<Option<MediumAlarm>>>,
}

impl Recorder {
    /// A recorder whose `failing` calls fail.
    pub(super) fn failing(failing: impl IntoIterator<Item = Call>) -> Self {
        Self {
            calls: Arc::default(),
            failing: Arc::new(failing.into_iter().collect()),
            alarm: Arc::default(),
        }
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
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, call: Call) -> Result<(), PortError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
        if self.failing.contains(&call) {
            return Err(PortError::Refused(io::Error::other(format!(
                "{call:?} fails"
            ))));
        }
        Ok(())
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

    fn create(
        &mut self,
        radio: Radio,
    ) -> impl Future<Output = Result<FakeRadio, PortError>> + Send {
        ready(
            self.recorder
                .record(Call::CreateRadio(radio))
                .map(|()| FakeRadio(radio)),
        )
    }

    fn move_to(
        &mut self,
        radio: FakeRadio,
        into: &NetnsFd,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        ready(self.recorder.record(Call::MoveRadio(radio.0, into.netns())))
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
        &mut self,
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
}

/// Fake wmediumd: `clean` finds `leftover`.
#[derive(Debug)]
pub(super) struct FakeMedium {
    recorder: Recorder,
    leftover: MediumLeftover,
}

/// A medium [`FakeMedium`] started.
#[derive(Debug)]
pub(super) struct FakeStarted;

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
            (FakeStarted, watch)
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

impl FakeContainers {
    pub(super) fn new(recorder: &Recorder, existing: Vec<NodeId>) -> Self {
        Self {
            recorder: recorder.clone(),
            existing,
        }
    }

    /// Records `call` when the future runs.
    fn lazily(&self, call: Call) -> impl Future<Output = Result<(), PortError>> + Send + use<> {
        let recorder = self.recorder.clone();
        async move { recorder.record(call) }
    }
}

impl Containers for FakeContainers {
    type Prepared = FakePrepared;

    fn prepare(
        &self,
        container: NodeContainer<'_>,
    ) -> impl Future<Output = Result<FakePrepared, PortError>> + Send {
        let node = container.node();
        let recorded = self.lazily(Call::PrepareContainer(node));
        async move { recorded.await.map(|()| FakePrepared(node)) }
    }

    fn boot(&self, container: &FakePrepared) -> impl Future<Output = Result<(), PortError>> + Send {
        self.lazily(Call::BootContainer(container.0))
    }

    fn remove(
        &self,
        container: FakePrepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.lazily(Call::RemoveContainer(container.0))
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
        self.lazily(Call::RemoveContainer(node))
    }
}

/// The fake ports.
pub(super) type FakePorts =
    Ports<FakeRadios, FakeNamespaces, FakeLinks, FakeMedium, FakeContainers>;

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
    }
}
