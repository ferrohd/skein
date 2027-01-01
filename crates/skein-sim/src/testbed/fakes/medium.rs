// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake wmediumd: the setup's and its teardown's, its air the setup's and the play's, and what an
//! earlier run left for `clean`.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::time::Instant;

use super::{Call, CallLog};
use crate::testbed::lock;
use crate::testbed::ports::{
    Air, LeftoverMedium, Medium, MediumAlarm, MediumError, MediumLeftover, MediumWatch,
};
use crate::testbed::wmediumd::WmediumdConfig;
use crate::testbed::wserver::{LinkUpdate, WserverError};

/// Fake wmediumd: once started, its air ([`FakeStarted`]) takes every link set, or refuses those
/// after the first few if told to; it can stop by itself. Its clones share its air, so a test
/// keeps one to look at it or stop it.
#[derive(Debug, Clone)]
pub(in crate::testbed) struct FakeMedium {
    log: CallLog,
    air: Arc<Mutex<FakeAir>>,
}

/// What the fake medium's links took, and its alarm.
#[derive(Debug, Default)]
struct FakeAir {
    /// Every set it took, in order, with the time it came.
    taken: Vec<(Instant, Vec<LinkUpdate>)>,
    /// The link sets so far, those it refused too.
    sets: usize,
    /// How many link sets it takes before it refuses every other, if it does.
    takes: Option<usize>,
    /// The alarm of the medium started last.
    alarm: Option<MediumAlarm>,
}

impl FakeMedium {
    /// A medium whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog) -> Self {
        Self {
            log: log.clone(),
            air: Arc::default(),
        }
    }

    /// The same, which takes `sets` link sets and refuses the others, as a wmediumd that lost its
    /// stations would.
    pub(in crate::testbed) fn refusing_sets_after(self, sets: usize) -> Self {
        self.air().takes = Some(sets);
        self
    }

    /// Every update its links took, in order.
    pub(in crate::testbed) fn updates(&self) -> Vec<LinkUpdate> {
        let air = self.air();
        air.taken
            .iter()
            .flat_map(|(_, set)| set.iter().copied())
            .collect()
    }

    /// Every set its links took, in order, with the time it came.
    pub(in crate::testbed) fn sets(&self) -> Vec<(Instant, Vec<LinkUpdate>)> {
        self.air().taken.clone()
    }

    /// The medium stops by itself, as a killed wmediumd does.
    pub(in crate::testbed) fn stop_by_itself(&self) {
        if let Some(alarm) = self.air().alarm.take() {
            alarm.ring();
        }
    }

    fn air(&self) -> MutexGuard<'_, FakeAir> {
        lock(&self.air)
    }
}

impl Medium for FakeMedium {
    type Started = FakeStarted;

    fn start(
        &mut self,
        config: &WmediumdConfig,
    ) -> impl Future<Output = Result<(FakeStarted, MediumWatch), MediumError>> + Send {
        let made = self
            .log
            .call::<MediumError>(Call::StartMedium(config.stations().count()));
        let started = FakeStarted {
            log: self.log.clone(),
            air: Arc::clone(&self.air),
        };
        async move {
            made.await?;
            let (alarm, watch) = MediumWatch::new();
            lock(&started.air).alarm = Some(alarm);
            Ok((started, watch))
        }
    }

    fn stop(&mut self, _: FakeStarted) -> impl Future<Output = Result<(), MediumError>> + Send {
        self.log.call(Call::StopMedium)
    }
}

/// A medium [`FakeMedium`] started: its links.
#[derive(Debug)]
pub(in crate::testbed) struct FakeStarted {
    log: CallLog,
    air: Arc<Mutex<FakeAir>>,
}

impl Air for FakeStarted {
    fn set(
        &mut self,
        updates: &[LinkUpdate],
    ) -> impl Future<Output = Result<(), MediumError>> + Send {
        let made = self.log.call::<MediumError>(Call::SetLinks(updates.len()));
        let air = Arc::clone(&self.air);
        let updates = updates.to_vec();
        async move {
            let came = Instant::now();
            let made = made.await;
            let mut air = lock(&air);
            let earlier = air.sets;
            air.sets = earlier.saturating_add(1);
            made?;
            if air.takes.is_some_and(|takes| earlier >= takes) {
                // wmediumd refuses the set.
                return Err(WserverError::StationNotFound.into());
            }
            air.taken.push((came, updates));
            Ok(())
        }
    }
}

/// Fake wmediumd that an earlier run left: `clean` finds `leftover`.
#[derive(Debug)]
pub(in crate::testbed) struct FakeLeftoverMedium {
    log: CallLog,
    leftover: MediumLeftover,
}

impl FakeLeftoverMedium {
    /// What an earlier run left, `leftover`, whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog, leftover: MediumLeftover) -> Self {
        Self {
            log: log.clone(),
            leftover,
        }
    }
}

impl LeftoverMedium for FakeLeftoverMedium {
    fn clean(&mut self) -> impl Future<Output = Result<MediumLeftover, MediumError>> + Send {
        self.log.answer(Call::CleanMedium, self.leftover)
    }
}
