// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use std::sync::Arc;

use skein_common::identity::NodeId;

use crate::testbed::plan::Netns;

use super::{NetnsFd, PlacedVeth};

impl NetnsFd {
    /// A namespace that is not one, for the fakes: its descriptor is `/dev/null`'s.
    pub(in crate::testbed) fn fake(netns: Netns) -> Self {
        let file = std::fs::File::open("/dev/null").expect("/dev/null");
        Self {
            netns,
            fd: Arc::new(file.into()),
        }
    }
}

impl PlacedVeth<'_> {
    /// The node whose link it is.
    #[must_use]
    pub(crate) const fn node(&self) -> NodeId {
        match self.ends[0].what.netns() {
            Netns::Node(node) | Netns::Eud(node) => node,
        }
    }
}
