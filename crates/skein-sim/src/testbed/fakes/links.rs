// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake rtnetlink, for the setup and the play.

use std::future::Future;

use super::{Call, CallLog};
use crate::testbed::netns::{NetnsFd, Placed, PlacedVeth};
use crate::testbed::plan::{NodeBed, VethEnd};
use crate::testbed::ports::{LinkEvents, Links, PortError};

/// Fake rtnetlink.
#[derive(Debug)]
pub(in crate::testbed) struct FakeLinks {
    log: CallLog,
}

impl FakeLinks {
    /// Links whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog) -> Self {
        Self { log: log.clone() }
    }
}

impl Links for FakeLinks {
    fn add_eud_link(
        &self,
        link: PlacedVeth<'_>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.log.call(Call::AddEudLink(link.node()))
    }
}

impl LinkEvents for FakeLinks {
    fn set_state(
        &self,
        end: Placed<'_, VethEnd>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.log
            .call(Call::SetLinkState(end.netns().netns(), end.get().state()))
    }

    fn detach_node(&self, node: &NetnsFd) -> impl Future<Output = Result<(), PortError>> + Send {
        self.log.call(Call::DetachNode(node.netns()))
    }

    fn clear_node(
        &self,
        node: Placed<'_, &NodeBed>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        let kept = node.eud_port().map(|port| port.get().state());
        self.log.call(Call::ClearNode(node.netns().netns(), kept))
    }
}
