// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plans for the testbed's tests: of nodes alone, of a run with a made-up system and passphrase,
//! and plans no run makes.

use std::sync::Arc;

use skein_common::identity::NodeId;
use skein_passphrase::Passphrase;
use skein_settings::NodeToml;
use skein_sim_model::ids::Seed;
use skein_sim_model::link::LinkPlan;
use skein_sim_model::scenario::{Eud, EudLink, ImageConfig, Run, Timeline};

use crate::testbed::node_system::NodeSystem;

use super::{NodeBed, Plan};

impl Plan {
    /// The same plan without `node`, whose radios stay in the link plan: a plan [`Plan::of`] never
    /// makes, in which no radio of `node` exists to read the `card_max` of.
    pub(in crate::testbed) fn without_node(mut self, node: NodeId) -> Self {
        self.nodes.retain(|bed| bed.id != node);
        self
    }

    /// The same plan with `events`, which may name nodes it lacks: a plan [`Plan::of`] never
    /// makes, whose events the setup cannot place.
    pub(in crate::testbed) fn with_events(self, events: Timeline) -> Self {
        Self { events, ..self }
    }

    /// A plan of these nodes, for tests that need no scenario: each node's `node.toml` sets its ID,
    /// and the system and the passphrase are made up.
    pub(in crate::testbed) fn of_nodes(
        nodes: impl IntoIterator<Item = (NodeId, Option<EudLink>)>,
    ) -> Self {
        let mut nodes: Vec<NodeBed> = nodes
            .into_iter()
            .map(|(id, eud)| NodeBed {
                id,
                eud: eud.map(|link| Eud {
                    link,
                    igmp: skein_sim_model::scenario::Igmp::Joins,
                }),
                node_toml: NodeToml::parse(format!("[node]\nid = {id}\n")).expect("node.toml"),
            })
            .collect();
        nodes.sort_by_key(|node| node.id);
        Self {
            nodes,
            system: NodeSystem::new("/nix/store/test-nixos-system-skein-sim".into())
                .expect("system"),
            passphrase: Arc::new(
                Passphrase::from_file_content(TEST_PASSPHRASE).expect("passphrase"),
            ),
            links: LinkPlan::none(),
            events: Timeline::default(),
            flows: Vec::new(),
            seed: Seed::from(0),
        }
    }

    /// The plan of `run` with the node image's configuration `image`, for tests: the system and
    /// the passphrase are made up.
    pub(in crate::testbed) fn of_run(run: &Run, image: &ImageConfig) -> Self {
        Self::of(
            run,
            NodeSystem::new("/nix/store/test-nixos-system-skein-sim".into()).expect("system"),
            Passphrase::from_file_content(TEST_PASSPHRASE).expect("passphrase"),
            image,
        )
    }
}

/// The passphrase of [`Plan::of_nodes`].
pub(in crate::testbed) const TEST_PASSPHRASE: &[u8] = b"plan-of-nodes-passphrase";
