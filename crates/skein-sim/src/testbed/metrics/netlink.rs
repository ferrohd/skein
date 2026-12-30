// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every node's state over netlink, from sockets made in its namespace (ADR-111): rtnetlink finds
//! its mesh interface, `bat0`, whose index changes each time a boot makes it again; generic netlink
//! carries batman-adv's dumps and nl80211's. A socket stays in the namespace it was made in, so a
//! thread that enters the node's namespace through its file under `/run/netns` makes them, as the
//! flows' sockets are made (`traffic::sockets`); their connections then run on the runtime that
//! asked. A mesh interface or a wireless interface that is not there (`ENODEV`) is a node that is
//! off or booting: no rows, not a failure. The EUDs' announcer reads the nodes' translation tables
//! through the same sockets (ADR-132).

use std::path::{Path, PathBuf};

use futures::TryStreamExt as _;
use genetlink::GenetlinkHandle;
use skein_common::identity::{MacAddress, NodeId};
use tokio_util::task::AbortOnDropHandle;
use wl_nl80211::{Nl80211Error, Nl80211Handle};

use super::{Interface, NodeState, NodeStates, ScrapeError, Station, nl80211};
use crate::testbed::batman::{self, Neighbour, Route};
use crate::testbed::genl;
use crate::testbed::netns::{Entrance, in_netns};
use crate::testbed::plan::Netns;
use crate::testbed::ports::{NetlinkSocket, PortError, gone, refused, run_connection};

/// The node's mesh interface (ADR-100, 04 §5).
const MESH_INTERFACE: &str = "bat0";

/// The nodes' states in the named namespaces under a directory, `/run/netns` on simhost.
#[derive(Debug, Clone)]
pub(crate) struct NetnsStates {
    dir: PathBuf,
}

impl NetnsStates {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
        }
    }
}

/// A node's sockets: rtnetlink, and generic netlink for batman-adv and nl80211; their
/// connections' tasks, which own the sockets, are aborted when it is dropped.
#[derive(Debug)]
pub(crate) struct NetnsState {
    rtnl: rtnetlink::Handle,
    genl: GenetlinkHandle,
    _connections: [AbortOnDropHandle<()>; 2],
}

impl NodeStates for NetnsStates {
    type State = NetnsState;

    async fn open(&self, node: NodeId) -> Result<NetnsState, PortError> {
        let entrance = Entrance::Named {
            dir: &self.dir,
            netns: Netns::Node(node),
        };
        let (route, generic) = in_netns(entrance, || {
            let route = rtnetlink::new_connection()
                .map_err(|e| PortError::Socket(NetlinkSocket::Route, e))?;
            let generic = genetlink::new_connection().map_err(PortError::GenericSocket)?;
            Ok((route, generic))
        })
        .await?;
        let (route_connection, rtnl, _) = route;
        let (generic_connection, genl, _) = generic;
        Ok(NetnsState {
            rtnl,
            genl,
            _connections: [
                AbortOnDropHandle::new(tokio::spawn(run_connection(
                    NetlinkSocket::Route,
                    route_connection,
                ))),
                AbortOnDropHandle::new(tokio::spawn(run_connection(
                    NetlinkSocket::Generic,
                    generic_connection,
                ))),
            ],
        })
    }
}

impl NetnsState {
    /// The index of the node's mesh interface, if it has one.
    async fn mesh(&self) -> Result<Option<u32>, ScrapeError> {
        let mut links = self.rtnl.link().dump().match_name(MESH_INTERFACE).execute();
        match links.try_next().await.map_err(refused) {
            Ok(link) => Ok(link.map(|link| link.header.index)),
            Err(PortError::Refused(e)) if gone(&e) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// batman-adv's dump of `request` for the node's mesh interface; none without one.
    async fn batman(
        &self,
        request: fn(u32) -> genl::Message<batman::Batadv>,
    ) -> Result<Vec<genl::Message<batman::Batadv>>, ScrapeError> {
        let Some(mesh) = self.mesh().await? else {
            return Ok(Vec::new());
        };
        match genl::dump(&self.genl, request(mesh)).await {
            Ok(replies) => Ok(replies),
            // Gone since it was found, or without an active interface while the node boots or goes
            // off: no rows, not a failure (ADR-111 item 7).
            Err(PortError::Refused(e)) if gone(&e) || batman::inactive(&e) => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    /// The local clients of the node's translation table: those behind its own bridge, once per
    /// VLAN; none without a mesh interface.
    pub(crate) async fn local_clients(&self) -> Result<Vec<MacAddress>, ScrapeError> {
        let replies = self.batman(batman::local_translations).await?;
        Ok(batman::local_clients(&replies)?)
    }

    fn nl80211(&self) -> Nl80211Handle {
        Nl80211Handle::from(self.genl.clone())
    }
}

impl NodeState for NetnsState {
    async fn routes(&mut self) -> Result<Vec<Route>, ScrapeError> {
        let replies = self.batman(batman::originators).await?;
        Ok(batman::best_routes(&replies)?)
    }

    async fn neighbours(&mut self) -> Result<Vec<Neighbour>, ScrapeError> {
        let replies = self.batman(batman::neighbours).await?;
        Ok(batman::neighbours_of(&replies)?)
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
            .map_err(ScrapeError::Nl80211)?;
        Ok(nl80211::interfaces(
            replies.iter().map(|reply| &reply.payload),
        ))
    }

    async fn stations(&mut self, interface: Interface) -> Result<Vec<Station>, ScrapeError> {
        let replies: Result<Vec<_>, _> = self
            .nl80211()
            .station()
            .dump(interface.index())
            .execute()
            .await
            .try_collect()
            .await;
        match replies {
            Ok(replies) => nl80211::stations(replies.iter().map(|reply| &reply.payload))
                .map_err(ScrapeError::Stations),
            // Gone since it was found.
            Err(e) if refused_as_gone(&e) => Ok(Vec::new()),
            Err(e) => Err(ScrapeError::StationDump(e)),
        }
    }
}

/// Whether nl80211's failure `error` is the kernel's refusal because the interface asked about is
/// not there ([`gone`]).
fn refused_as_gone(error: &Nl80211Error) -> bool {
    matches!(error, Nl80211Error::NetlinkError { error, .. } if gone(&error.to_io()))
}
