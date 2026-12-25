// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! EUD links over rtnetlink: one `RTM_NEWLINK` makes the veth pair with each end already in its
//! namespace, named and addressed (as `ip link add … netns … type veth peer … netns …`), so the
//! ends' names never meet in simhost's namespace. The EUD's end then gets its IPv4 address
//! (ADR-110), from its own namespace, before it comes up.
//!
//! An end that is to be up is brought up afterwards, from its own namespace: while the pair is being
//! made its peer is not linked yet, so opening it fails (`veth_open`: `ENOTCONN`), and moving a
//! device into a namespace closes it. A netlink socket stays in the namespace it was made in, so a
//! thread that entered the namespace makes one. An EUD plugged in or out later is its end brought
//! up or down the same way, and a node's power-off clears its namespace over such a connection.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsFd as _, AsRawFd as _};

use futures::TryStreamExt as _;
use rtnetlink::packet_route::link::{InfoData, InfoKind, InfoVeth, LinkAttribute, LinkMessage};
use rtnetlink::{LinkMessageBuilder, LinkUnspec, LinkVeth};
use tokio_util::task::AbortOnDropHandle;

use super::netns::{Entrance, NetnsFd, Placed, PlacedVeth, in_netns};
use super::plan::{LinkState, NodeBed, VethEnd};
use super::ports::{LinkEvents, Links, NetlinkSocket, PortError};

/// The links port over rtnetlink.
#[derive(Debug)]
pub(crate) struct Rtnl(Socket);

impl Rtnl {
    /// Opens the socket.
    ///
    /// # Errors
    /// [`PortError::Socket`] if the socket cannot be opened.
    pub(crate) fn connect() -> Result<Self, PortError> {
        let (connection, handle, _) =
            rtnetlink::new_connection().map_err(|e| PortError::Socket(NetlinkSocket::Route, e))?;
        Ok(Self(Socket::spawn(handle, connection)))
    }
}

impl Links for Rtnl {
    async fn add_eud_link(&self, link: PlacedVeth<'_>) -> Result<(), PortError> {
        let ends = link.ends();
        let [node_end, eud_end] = ends;
        let peer = end(LinkMessageBuilder::<LinkUnspec>::new(), eud_end).build();
        let message = end(
            LinkMessageBuilder::<LinkVeth>::new_with_info_kind(InfoKind::Veth),
            node_end,
        )
        .set_info_data(InfoData::Veth(InfoVeth::Peer(peer)))
        .build();
        self.0
            .handle
            .link()
            .add(message)
            .execute()
            .await
            .map_err(refused)?;
        for end in ends {
            if let Some(ip) = end.get().ip() {
                add_ip(end, ip).await?;
            }
        }
        for end in ends {
            match end.get().state() {
                LinkState::Up => set_state(end).await?,
                LinkState::Down => {}
            }
        }
        Ok(())
    }
}

impl LinkEvents for Rtnl {
    async fn set_state(&self, end: Placed<'_, VethEnd>) -> Result<(), PortError> {
        set_state(end).await
    }

    async fn clear_node(&self, node: Placed<'_, &NodeBed>) -> Result<(), PortError> {
        let eud = node.eud_port();
        Socket::open_in(node.netns())
            .await?
            .clear(eud.map(|end| *end.get()))
            .await?;
        match eud {
            Some(end) => set_state(end).await,
            None => Ok(()),
        }
    }

    async fn probe_detach(
        &self,
        node: Placed<'_, &NodeBed>,
        how: super::probe::Detach,
    ) -> Result<(), PortError> {
        Socket::open_in(node.netns()).await?.detach(how).await
    }
}

/// The loopback, which every namespace has from its start.
const LOOPBACK: &str = "lo";

/// `builder` for the veth end `end`, made in its namespace, down.
fn end<T>(builder: LinkMessageBuilder<T>, end: Placed<'_, VethEnd>) -> LinkMessageBuilder<T> {
    let (end, netns) = end.into_parts();
    builder
        .name(end.name().as_str())
        .address(end.address().octets().to_vec())
        .setns_by_fd(netns.as_fd().as_raw_fd())
}

/// Gives `end` its IPv4 address, `ip`, over a connection made in its namespace.
async fn add_ip(end: Placed<'_, VethEnd>, ip: Ipv4Addr) -> Result<(), PortError> {
    let (end, netns) = end.into_parts();
    Socket::open_in(netns).await?.add_ip(end, ip).await
}

/// Brings `end` up or down as its state says, over a connection made in its namespace.
async fn set_state(end: Placed<'_, VethEnd>) -> Result<(), PortError> {
    let (end, netns) = end.into_parts();
    Socket::open_in(netns).await?.set_state(end).await
}

fn refused(e: rtnetlink::Error) -> PortError {
    if let rtnetlink::Error::NetlinkError(message) = &e {
        PortError::Refused(message.to_io())
    } else {
        PortError::Rtnetlink(e)
    }
}

/// An rtnetlink socket: the handle requests go through, and the task running its connection,
/// which owns the socket and is aborted when this is dropped (ADR-157). One opened in a node's or
/// an EUD's namespace ([`Self::open_in`]) is taken by what it does there, so its connection is
/// aborted as that ends, an early error included.
#[derive(Debug)]
struct Socket {
    handle: rtnetlink::Handle,
    _connection: AbortOnDropHandle<()>,
}

impl Socket {
    /// The socket of `handle`, its `connection` spawned onto the current runtime.
    fn spawn(
        handle: rtnetlink::Handle,
        connection: impl Future<Output = ()> + Send + 'static,
    ) -> Self {
        Self {
            handle,
            _connection: AbortOnDropHandle::new(tokio::spawn(connection)),
        }
    }

    /// A socket in `netns`, made by a thread that entered the namespace and ends afterwards
    /// ([`in_netns`]); its connection runs on the current runtime.
    async fn open_in(netns: &NetnsFd) -> Result<Self, PortError> {
        let (connection, handle, _) = in_netns(Entrance::Held(netns), || {
            rtnetlink::new_connection().map_err(|e| PortError::Socket(NetlinkSocket::Route, e))
        })
        .await?;
        Ok(Self::spawn(handle, connection))
    }

    /// Removes every link of its namespace but the loopback and `eud`.
    async fn clear(self, eud: Option<VethEnd>) -> Result<(), PortError> {
        let links: Vec<LinkMessage> = self
            .handle
            .link()
            .get()
            .execute()
            .try_collect()
            .await
            .map_err(refused)?;
        let keep =
            |name: &str| name == LOOPBACK || eud.is_some_and(|end| end.name().as_str() == name);
        for link in links {
            // The attributes grow with the kernel's: `if let` takes the one wanted.
            let named = link.attributes.iter().find_map(|attribute| {
                if let LinkAttribute::IfName(name) = attribute {
                    Some(name.as_str())
                } else {
                    None
                }
            });
            if named.is_some_and(keep) {
                continue;
            }
            match self.handle.link().del(link.header.index).execute().await {
                Ok(()) => {}
                // Gone with one removed before it, such as a veth's peer.
                Err(rtnetlink::Error::NetlinkError(message))
                    if message.to_io().raw_os_error() == Some(nix::libc::ENODEV) => {}
                Err(e) => return Err(refused(e)),
            }
        }
        Ok(())
    }

    /// Gives `end` its IPv4 address, `ip`.
    async fn add_ip(self, end: VethEnd, ip: Ipv4Addr) -> Result<(), PortError> {
        let link = self
            .handle
            .link()
            .get()
            .match_name(end.name().as_str().to_owned())
            .execute()
            .try_next()
            .await
            .map_err(refused)?
            .ok_or(PortError::NoReply)?;
        self.handle
            .address()
            .add(link.header.index, IpAddr::V4(ip), end.prefix_length())
            .execute()
            .await
            .map_err(refused)
    }

    /// PROBE (#540): does `how` to its namespace's mesh interfaces, each request timed and marked in
    /// the kernel's log.
    async fn detach(self, how: super::probe::Detach) -> Result<(), PortError> {
        use super::probe::{Detach, kmsg, took};
        let bands = ["mesh24", "mesh5"];
        match how {
            Detach::Nothing => Ok(()),
            Detach::DeleteBat0 => {
                let bat0 = self
                    .handle
                    .link()
                    .get()
                    .match_name("bat0".to_owned())
                    .execute()
                    .try_next()
                    .await
                    .map_err(refused)?
                    .ok_or(PortError::NoReply)?;
                kmsg("del bat0 begins");
                let began = std::time::Instant::now();
                let deleted = self.handle.link().del(bat0.header.index).execute().await;
                took("detach", "del bat0", began);
                kmsg("del bat0 ends");
                deleted.map_err(refused)
            }
            Detach::NoMaster | Detach::Down => {
                for band in bands {
                    let link = LinkUnspec::new_with_name(band);
                    let (link, what) = if how == Detach::NoMaster {
                        (link.nocontroller(), format!("{band} nomaster"))
                    } else {
                        (link.down(), format!("{band} down"))
                    };
                    kmsg(&format!("{what} begins"));
                    let began = std::time::Instant::now();
                    let set = self.handle.link().set(link.build()).execute().await;
                    took("detach", &what, began);
                    kmsg(&format!("{what} ends"));
                    set.map_err(refused)?;
                }
                Ok(())
            }
        }
    }

    /// Brings `end` up or down as its state says.
    async fn set_state(self, end: VethEnd) -> Result<(), PortError> {
        let link = LinkUnspec::new_with_name(end.name().as_str());
        let link = match end.state() {
            LinkState::Up => link.up(),
            LinkState::Down => link.down(),
        };
        self.handle
            .link()
            .set(link.build())
            .execute()
            .await
            .map_err(refused)
    }
}

#[cfg(test)]
mod tests {
    use skein_common::testing::node_id;
    use skein_sim_model::scenario::EudLink;

    use super::*;
    use crate::testbed::fakes;
    use crate::testbed::plan::EudVeth;

    /// What `request` returns on a socket whose requests fail, and whether the task in its
    /// connection's place, which runs until aborted, ended within a minute of paused time after.
    async fn on_failing_socket(
        request: impl AsyncFnOnce(Socket) -> Result<(), PortError>,
    ) -> (Result<(), PortError>, bool) {
        let (connection, handle, _) = rtnetlink::new_connection().expect("an rtnetlink socket");
        // Without its connection the handle's requests fail as they are made: none reaches the
        // kernel, so no link of the machine running the test is touched.
        drop(connection);
        let (stand_in, mut ended) = fakes::until_aborted();
        let returned = request(Socket::spawn(handle, stand_in)).await;
        (returned, ended.within_a_minute().await)
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_that_fails_early_aborts_the_connection_of_its_socket() {
        let end = EudVeth::new(node_id(1), EudLink::Attached).eud_end();
        let ip = end.ip().expect("the EUD's end has an address");
        // Each fails on its first request: `add_ip` before the address is added, `clear` before
        // a link is removed.
        for (case, (returned, aborted)) in [
            (
                "add_ip",
                on_failing_socket(async |socket| socket.add_ip(end, ip).await).await,
            ),
            (
                "set_state",
                on_failing_socket(async |socket| socket.set_state(end).await).await,
            ),
            (
                "clear",
                on_failing_socket(async |socket| socket.clear(Some(end)).await).await,
            ),
        ] {
            assert!(
                matches!(
                    returned,
                    Err(PortError::Rtnetlink(rtnetlink::Error::RequestFailed))
                ),
                "{case}: {returned:?}"
            );
            assert!(aborted, "{case}: the connection's task is aborted");
        }
    }
}
