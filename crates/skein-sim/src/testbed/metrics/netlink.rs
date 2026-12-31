// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every node's state over netlink, from sockets made in its namespace (ADR-111): rtnetlink finds
//! its mesh interface, `bat0`, whose index changes each time a boot makes it again; generic netlink
//! carries batman-adv's dumps and nl80211's. A socket stays in the namespace it was made in, so a
//! thread that enters the node's namespace through its entrance makes them, as the flows' sockets
//! are made (`traffic::sockets`); their connections then run on the runtime that asked. A mesh
//! interface or a wireless interface that is not there (`ENODEV`) is a node that is off or
//! booting: no rows, not a failure. The EUDs' announcer reads the nodes' translation tables through
//! the same sockets (ADR-132).

use futures::TryStreamExt as _;
use genetlink::GenetlinkHandle;
use skein_common::identity::{MacAddress, NodeId};
use wl_nl80211::Nl80211Handle;

use super::{NodeState, NodeStates, ScrapeError};
use crate::testbed::netlink::batman::{self, Neighbour, Route};
use crate::testbed::netlink::nl80211::{self, Interface, Station};
use crate::testbed::netlink::{
    Connection, GONE, IfIndex, NetlinkError, Opened, genl, nl80211_refused, refused,
};
use crate::testbed::netns::in_netns;
use crate::testbed::plan::Netns;
use crate::testbed::ports::{Entrances, PortError};

/// The node's mesh interface (ADR-100, 04 §5).
const MESH_INTERFACE: &str = "bat0";

/// The nodes' states in their namespaces, each entered through its entrance.
#[derive(Debug, Clone)]
pub(crate) struct NetnsStates {
    entrances: Entrances,
}

impl NetnsStates {
    pub(crate) fn new(entrances: &Entrances) -> Self {
        Self {
            entrances: entrances.clone(),
        }
    }
}

/// A node's sockets: rtnetlink, and generic netlink for batman-adv and nl80211; their
/// connections' tasks, which own the sockets, are aborted when it is dropped.
#[derive(Debug)]
pub(crate) struct NetnsState {
    rtnl: Connection<rtnetlink::Handle>,
    genl: Connection<GenetlinkHandle>,
}

impl NodeStates for NetnsStates {
    type State = NetnsState;

    async fn open(&self, node: NodeId) -> Result<NetnsState, PortError> {
        let entrance = self.entrances.get(Netns::Node(node))?;
        let (route, generic) = in_netns(entrance, || {
            let route = Opened::<rtnetlink::Handle>::open()?;
            let generic = Opened::<GenetlinkHandle>::open()?;
            Ok((route, generic))
        })
        .await?;
        Ok(NetnsState {
            rtnl: route.spawn(),
            genl: generic.spawn(),
        })
    }
}

impl NetnsState {
    /// The index of the node's mesh interface, if it has one.
    async fn mesh(&self) -> Result<Option<IfIndex>, ScrapeError> {
        let mut links = self
            .rtnl
            .handle()
            .link()
            .dump()
            .match_name(MESH_INTERFACE)
            .execute();
        match links.try_next().await.map_err(refused) {
            // rtnetlink numbers no interface 0.
            Ok(link) => Ok(link.and_then(|link| IfIndex::new(link.header.index))),
            Err(NetlinkError::Refused(GONE)) => Ok(None),
            Err(e) => Err(ScrapeError::Port(e.into())),
        }
    }

    /// batman-adv's dump of `request` for the node's mesh interface; `None` without an active one.
    async fn batman(
        &self,
        request: fn(IfIndex) -> genl::Message<batman::Batadv>,
    ) -> Result<Option<Vec<genl::Message<batman::Batadv>>>, ScrapeError> {
        let Some(mesh) = self.mesh().await? else {
            return Ok(None);
        };
        match genl::dump(self.genl.handle(), request(mesh)).await {
            Ok(replies) => Ok(Some(replies)),
            // Gone since it was found, or without an active interface while the node boots or goes
            // off: no rows, not a failure (ADR-111 item 7).
            Err(NetlinkError::Refused(GONE | batman::INACTIVE)) => Ok(None),
            Err(e) => Err(ScrapeError::Port(e.into())),
        }
    }

    /// The local clients of the node's translation table: those behind its own bridge, once per
    /// VLAN; `None` without an active mesh interface, so without a table.
    pub(crate) async fn local_clients(&self) -> Result<Option<Vec<MacAddress>>, ScrapeError> {
        let Some(replies) = self.batman(batman::local_translations).await? else {
            return Ok(None);
        };
        Ok(Some(batman::local_clients(&replies)?))
    }

    fn nl80211(&self) -> Nl80211Handle {
        Nl80211Handle::from(self.genl.handle().clone())
    }
}

impl NodeState for NetnsState {
    async fn routes(&mut self) -> Result<Vec<Route>, ScrapeError> {
        let replies = self.batman(batman::originators).await?;
        Ok(batman::best_routes(replies.as_deref().unwrap_or_default())?)
    }

    async fn neighbours(&mut self) -> Result<Vec<Neighbour>, ScrapeError> {
        let replies = self.batman(batman::neighbours).await?;
        Ok(batman::neighbours_of(
            replies.as_deref().unwrap_or_default(),
        )?)
    }

    async fn interfaces(&mut self) -> Result<Vec<Interface>, ScrapeError> {
        let replies: Vec<_> = self
            .nl80211()
            .interface()
            .get(Vec::new())
            .execute()
            .await
            .try_collect()
            .await
            .map_err(|e| ScrapeError::Nl80211(nl80211_refused(e)))?;
        Ok(nl80211::interfaces(
            replies.iter().map(|reply| &reply.payload),
        ))
    }

    async fn stations(&mut self, interface: Interface) -> Result<Vec<Station>, ScrapeError> {
        let replies: Result<Vec<_>, _> = self
            .nl80211()
            .station()
            .dump(interface.index().get())
            .execute()
            .await
            .try_collect()
            .await;
        match replies.map_err(nl80211_refused) {
            Ok(replies) => nl80211::stations(replies.iter().map(|reply| &reply.payload))
                .map_err(ScrapeError::Stations),
            // Gone since it was found.
            Err(NetlinkError::Refused(GONE)) => Ok(Vec::new()),
            Err(e) => Err(ScrapeError::StationDump(e)),
        }
    }
}
