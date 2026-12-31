// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake containers: the setup's, its teardown's and the play's, and those an earlier run left for
//! `clean`.

use std::future::Future;

use skein_common::identity::NodeId;

use super::{Call, CallLog};
use crate::testbed::plan::NodeContainer;
use crate::testbed::ports::{ContainerError, ContainerPower, Containers, LeftoverContainers};

/// Fake containers.
#[derive(Debug)]
pub(in crate::testbed) struct FakeContainers {
    log: CallLog,
}

impl FakeContainers {
    /// Containers whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog) -> Self {
        Self { log: log.clone() }
    }
}

/// A container [`FakeContainers`] prepared.
#[derive(Debug)]
pub(in crate::testbed) struct FakePrepared(NodeId);

impl FakePrepared {
    /// Node `node`'s container, as if prepared.
    pub(in crate::testbed) const fn new(node: NodeId) -> Self {
        Self(node)
    }
}

impl Containers for FakeContainers {
    type Prepared = FakePrepared;

    fn prepare(
        &self,
        container: NodeContainer<'_>,
    ) -> impl Future<Output = Result<FakePrepared, ContainerError>> + Send {
        let node = container.node();
        self.log
            .answer(Call::PrepareContainer(node), FakePrepared(node))
    }

    fn boot(
        &self,
        container: &FakePrepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send {
        self.log.call(Call::BootContainer(container.0))
    }

    fn remove(
        &self,
        container: FakePrepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send {
        self.log.call(Call::RemoveContainer(container.0))
    }
}

impl ContainerPower for FakeContainers {
    fn shut_down(
        &self,
        container: &FakePrepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send {
        self.log.call(Call::ShutDownContainer(container.0))
    }

    fn crash(
        &self,
        container: &FakePrepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send {
        self.log.call(Call::CrashContainer(container.0))
    }
}

/// Fake containers an earlier run left: `list` finds `existing`.
#[derive(Debug)]
pub(in crate::testbed) struct FakeLeftoverContainers {
    log: CallLog,
    existing: Vec<NodeId>,
}

impl FakeLeftoverContainers {
    /// The containers of the nodes `existing`, whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog, existing: Vec<NodeId>) -> Self {
        Self {
            log: log.clone(),
            existing,
        }
    }
}

impl LeftoverContainers for FakeLeftoverContainers {
    fn list(&self) -> impl Future<Output = Result<Vec<NodeId>, ContainerError>> + Send {
        self.log.answer(Call::ListContainers, self.existing.clone())
    }

    fn remove_leftover(
        &self,
        node: NodeId,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send {
        self.log.call(Call::RemoveContainer(node))
    }
}
