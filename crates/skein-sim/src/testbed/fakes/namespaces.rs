// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake namespace files: the setup's and its teardown's, and those an earlier run left for `clean`.

use std::future::Future;

use super::{Call, CallLog};
use crate::testbed::plan::Netns;
use crate::testbed::ports::{LeftoverNamespaces, Namespaces, NetnsError, NetnsFd, NewNetns};

/// Fake namespace files: its namespaces are held open as `/dev/null`.
#[derive(Debug)]
pub(in crate::testbed) struct FakeNamespaces {
    log: CallLog,
}

impl FakeNamespaces {
    /// Namespaces whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog) -> Self {
        Self { log: log.clone() }
    }
}

impl Namespaces for FakeNamespaces {
    fn make(&mut self, new: NewNetns) -> impl Future<Output = Result<NetnsFd, NetnsError>> + Send {
        let made = self.log.call(Call::AddNamespace(new.netns()));
        async move { made.await.map(|()| NetnsFd::fake(new.netns())) }
    }

    fn delete(&mut self, netns: NetnsFd) -> impl Future<Output = Result<(), NetnsError>> + Send {
        self.log.call(Call::DeleteNamespace(netns.netns()))
    }
}

/// Fake namespace files an earlier run left: `list` finds `existing`.
#[derive(Debug)]
pub(in crate::testbed) struct FakeLeftoverNamespaces {
    log: CallLog,
    existing: Vec<Netns>,
}

impl FakeLeftoverNamespaces {
    /// The namespaces `existing`, whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog, existing: Vec<Netns>) -> Self {
        Self {
            log: log.clone(),
            existing,
        }
    }
}

impl LeftoverNamespaces for FakeLeftoverNamespaces {
    fn list(&mut self) -> impl Future<Output = Result<Vec<Netns>, NetnsError>> + Send {
        self.log.answer(Call::ListNamespaces, self.existing.clone())
    }

    fn delete_leftover(
        &mut self,
        netns: Netns,
    ) -> impl Future<Output = Result<(), NetnsError>> + Send {
        self.log.call(Call::DeleteNamespace(netns))
    }
}
