// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The log the port fakes share: every call, in order, with the time it came (tokio's clock, paused
//! in the tests that need it) and which of the files a test watches existed then, and the rules
//! that say what becomes of some occurrences of a call.

use std::future::{self, Future};
use std::io;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nix::errno::Errno;
use skein_common::identity::NodeId;
use skein_common::radio::Khz;
use skein_systemd::SystemdError;
use tokio::time::Instant;

use super::Transcript;
use crate::testbed::netlink::NetlinkError;
use crate::testbed::netns::NETNS_DIR;
use crate::testbed::plan::{LinkState, Netns, Radio};
use crate::testbed::ports::{
    ContainerError, FileAction, FileError, LinkError, MediumError, NetnsError, RadarError,
    RadioError,
};
use crate::testbed::units::Unit;

/// How many times a slow call lets the others run before it is made.
const SLOW_YIELDS: usize = 3;

/// A call to a port: one transcript for every port, so a test sees their order across the ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::testbed) enum Call {
    // hwsim.
    CreateRadio(Radio),
    ReadCardMax(Radio, Khz),
    MoveRadio(Radio, Netns),
    DestroyRadios,
    /// A node's radios destroyed.
    DestroyNodeRadios(NodeId),
    // The namespace files.
    AddNamespace(Netns),
    DeleteNamespace(Netns),
    ListNamespaces,
    // rtnetlink.
    AddEudLink(NodeId),
    /// A veth end brought up or down, in the namespace given.
    SetLinkState(Netns, LinkState),
    /// A node's interfaces taken out of their masters, in the namespace given.
    DetachNode(Netns),
    /// A node's namespace cleared, with the state of the EUD port it kept, if it has one.
    ClearNode(Netns, Option<LinkState>),
    // wmediumd.
    /// With the number of stations of the configuration.
    StartMedium(usize),
    /// With the number of directions set.
    SetLinks(usize),
    StopMedium,
    CleanMedium,
    // The containers.
    PrepareContainer(NodeId),
    BootContainer(NodeId),
    ShutDownContainer(NodeId),
    CrashContainer(NodeId),
    RemoveContainer(NodeId),
    ListContainers,
    // hwsim's debugfs.
    SimulateRadar(Radio),
    // The run's recorder.
    /// It started.
    StartRecording,
    /// It stopped.
    StopRecording,
    // systemd, under the medium's and the containers' adapters.
    StartUnit(Unit),
    StopUnit(Unit),
    UnitState(Unit),
    /// A node's container's init killed.
    KillContainer(NodeId),
    /// A unit's failed state reset.
    ResetFailed(Unit),
}

/// Which occurrences of its call a [`Rule`] is for, counted from 1 in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Occurrence {
    Every,
    Nth(NonZeroUsize),
}

impl Occurrence {
    const fn includes(self, nth: usize) -> bool {
        match self {
            Self::Every => true,
            Self::Nth(n) => n.get() == nth,
        }
    }
}

/// What a [`Rule`] makes of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// It fails, as a port that refuses it.
    Fail,
    /// It lets the others run a few times before it is made, as a slow write.
    Slow,
    /// It takes this long once made, as a boot or a node's clear that takes seconds.
    Lasts(Duration),
    /// It never ends once made.
    Pending,
}

/// What becomes of some occurrences of a call: it fails ([`Rule::fail`]), is slow to be made
/// ([`Rule::slow`]), takes a while ([`Rule::lasting`]) or never ends ([`Rule::pending`]); every
/// occurrence of it, or the nth alone ([`Rule::nth`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::testbed) struct Rule {
    call: Call,
    effect: Effect,
    occurrence: Occurrence,
}

impl Rule {
    const fn every(call: Call, effect: Effect) -> Self {
        Self {
            call,
            effect,
            occurrence: Occurrence::Every,
        }
    }

    /// `call` fails, as a port that refuses it.
    pub(in crate::testbed) const fn fail(call: Call) -> Self {
        Self::every(call, Effect::Fail)
    }

    /// `call` lets the others run a few times before it is made, as a slow write.
    pub(in crate::testbed) const fn slow(call: Call) -> Self {
        Self::every(call, Effect::Slow)
    }

    /// `call` takes `time` once made, as a boot or a node's clear that takes seconds.
    pub(in crate::testbed) const fn lasting(call: Call, time: Duration) -> Self {
        Self::every(call, Effect::Lasts(time))
    }

    /// `call` never ends once made.
    pub(in crate::testbed) const fn pending(call: Call) -> Self {
        Self::every(call, Effect::Pending)
    }

    /// The same, for the `n`th occurrence of its call alone, counted from 1.
    pub(in crate::testbed) const fn nth(self, n: usize) -> Self {
        let Some(n) = NonZeroUsize::new(n) else {
            panic!("occurrences count from 1");
        };
        Self {
            occurrence: Occurrence::Nth(n),
            ..self
        }
    }
}

/// A call the log refused ([`Rule::fail`]), which each fake gives as its port's error: a refusal no
/// caller takes for anything but a failure, as it would `GONE`. The radios' and the links' is the
/// kernel's `EIO`, the namespaces' and the radar's an `EIO` on their files, the medium's and the
/// containers' the bus's refusal of a call to systemd.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::testbed) struct Refused;

impl From<Refused> for RadioError {
    fn from(Refused: Refused) -> Self {
        NetlinkError::Refused(Errno::EIO).into()
    }
}

impl From<Refused> for LinkError {
    fn from(Refused: Refused) -> Self {
        NetlinkError::Refused(Errno::EIO).into()
    }
}

impl From<Refused> for NetnsError {
    fn from(Refused: Refused) -> Self {
        FileError::new(FileAction::Open, NETNS_DIR, io::Error::from(Errno::EIO)).into()
    }
}

impl From<Refused> for MediumError {
    fn from(Refused: Refused) -> Self {
        bus_refused().into()
    }
}

impl From<Refused> for ContainerError {
    fn from(Refused: Refused) -> Self {
        bus_refused().into()
    }
}

impl From<Refused> for RadarError {
    fn from(Refused: Refused) -> Self {
        let trigger = "dfs_simulate_radar";
        FileError::new(FileAction::Write, trigger, io::Error::from(Errno::EIO)).into()
    }
}

/// The bus's refusal of a call to systemd.
fn bus_refused() -> SystemdError {
    SystemdError::Bus(zbus::Error::Failure("refused".to_owned()))
}

/// A call the log recorded: when it was made, and which of the watched files existed then.
#[derive(Debug, Clone)]
struct Made {
    at: Instant,
    call: Call,
    existing: Vec<bool>,
}

/// The calls of every port fake, each with the time it came, the rules for some of them, and the
/// files it looks for at each call. Its clones share it.
#[derive(Debug, Clone, Default)]
pub(in crate::testbed) struct CallLog {
    calls: Transcript<Made>,
    rules: Arc<Vec<Rule>>,
    watched: Arc<Vec<PathBuf>>,
}

impl CallLog {
    /// A log whose calls `rules` are for become what they say; the others are made at once, and
    /// succeed.
    pub(in crate::testbed) fn with(rules: impl IntoIterator<Item = Rule>) -> Self {
        Self {
            rules: Arc::new(rules.into_iter().collect()),
            ..Self::default()
        }
    }

    /// The same, which records at each call which of `files` exist: whether a call comes while
    /// the files an adapter writes are there.
    pub(in crate::testbed) fn watching(self, files: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            watched: Arc::new(files.into_iter().collect()),
            ..self
        }
    }

    /// The calls so far.
    pub(in crate::testbed) fn calls(&self) -> Vec<Call> {
        self.calls.locked().iter().map(|made| made.call).collect()
    }

    /// The calls so far, each with the time it came.
    pub(in crate::testbed) fn timed_calls(&self) -> Vec<(Instant, Call)> {
        self.calls
            .locked()
            .iter()
            .map(|made| (made.at, made.call))
            .collect()
    }

    /// The calls so far, each with which of the watched files ([`Self::watching`]) existed when it
    /// was made.
    pub(in crate::testbed) fn watched_calls(&self) -> Vec<(Call, Vec<bool>)> {
        self.calls
            .locked()
            .iter()
            .map(|made| (made.call, made.existing.clone()))
            .collect()
    }

    /// Makes `call` when the future first runs, as a real port acts only then: of calls made
    /// together, those not waited for are never made. As the rules for this occurrence of it say,
    /// it waits a few turns first, takes its time, never ends, or fails as its port does
    /// ([`Refused`]).
    pub(super) fn call<E: From<Refused>>(
        &self,
        call: Call,
    ) -> impl Future<Output = Result<(), E>> + Send + use<E> {
        let log = self.clone();
        async move {
            let coming = log.made(call).saturating_add(1);
            if log
                .effects(call, coming)
                .any(|effect| effect == Effect::Slow)
            {
                for _ in 0..SLOW_YIELDS {
                    tokio::task::yield_now().await;
                }
            }
            let nth = log.record(call);
            let (mut fails, mut lasts, mut pending) = (false, None, false);
            for effect in log.effects(call, nth) {
                match effect {
                    Effect::Fail => fails = true,
                    Effect::Slow => {}
                    Effect::Lasts(time) => lasts = Some(time),
                    Effect::Pending => pending = true,
                }
            }
            if let Some(time) = lasts {
                tokio::time::sleep(time).await;
            }
            if pending {
                future::pending::<()>().await;
            }
            if fails {
                return Err(Refused.into());
            }
            Ok(())
        }
    }

    /// The same, answering `value` once made.
    pub(super) fn answer<T: Send, E: From<Refused>>(
        &self,
        call: Call,
        value: T,
    ) -> impl Future<Output = Result<T, E>> + Send + use<T, E> {
        let made = self.call(call);
        async move { made.await.map(|()| value) }
    }

    /// How many times `call` was made.
    fn made(&self, call: Call) -> usize {
        self.calls
            .locked()
            .iter()
            .filter(|made| made.call == call)
            .count()
    }

    /// Records `call` now, with the watched files that exist; returns which occurrence of it this
    /// is.
    fn record(&self, call: Call) -> usize {
        let existing = self.watched.iter().map(|file| file.exists()).collect();
        let mut calls = self.calls.locked();
        calls.push(Made {
            at: Instant::now(),
            call,
            existing,
        });
        calls.iter().filter(|made| made.call == call).count()
    }

    /// What the rules make of the `nth` occurrence of `call`.
    fn effects(&self, call: Call, nth: usize) -> impl Iterator<Item = Effect> + '_ {
        self.rules
            .iter()
            .filter(move |rule| rule.call == call && rule.occurrence.includes(nth))
            .map(|rule| rule.effect)
    }
}

#[cfg(test)]
mod tests {
    use futures::FutureExt as _;
    use skein_common::testing::node_id;

    use super::*;

    #[test]
    fn a_rule_for_the_nth_occurrence_of_a_call_leaves_the_others_and_other_calls_alone() {
        let boot = |n| Call::BootContainer(node_id(n));
        let log = CallLog::with([Rule::fail(boot(4)).nth(2), Rule::fail(boot(7))]);
        let made: Vec<bool> = [boot(4), boot(7), boot(4), boot(4), boot(1)]
            .into_iter()
            .map(|call| {
                let made = log
                    .call::<Refused>(call)
                    .now_or_never()
                    .expect("made at once");
                made.is_ok()
            })
            .collect();
        assert_eq!(made, [true, false, false, true, true]);
        assert_eq!(log.calls(), [boot(4), boot(7), boot(4), boot(4), boot(1)]);
    }

    #[test]
    fn a_call_is_made_when_its_future_first_runs_and_one_never_run_is_never_made() {
        let log = CallLog::default();
        let never = log.call::<Refused>(Call::StopMedium);
        let made = log.call::<Refused>(Call::StartMedium(2));
        assert_eq!(log.calls(), []);
        made.now_or_never().expect("made at once").expect("made");
        drop(never);
        assert_eq!(log.calls(), [Call::StartMedium(2)]);
    }
}
