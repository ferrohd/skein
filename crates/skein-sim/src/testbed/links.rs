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
//! up or down the same way, and a node's power-off takes its interfaces out of their masters, then
//! clears its namespace, over such connections.

use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsFd as _, AsRawFd as _};

use futures::TryStreamExt as _;
use rtnetlink::packet_route::link::{InfoData, InfoKind, InfoVeth, LinkAttribute, LinkMessage};
use rtnetlink::{LinkMessageBuilder, LinkUnspec, LinkVeth};
use skein_common::radio::{IfIndex, IfName};
use tokio::runtime::Handle;

use super::netns::in_netns;
use super::plan::{LinkState, NodeBed, VethEnd};
use super::ports::{LinkError, LinkEvents, Links, NetnsFd, Placed, PlacedVeth};
use skein_netlink::{Connection, GONE, NetlinkError, Opened, Rtnetlink};

/// The links port over rtnetlink.
#[derive(Debug)]
pub(crate) struct Rtnl(Socket);

impl Rtnl {
    /// Opens the socket, its connection run on `runtime`.
    ///
    /// # Errors
    /// [`NetlinkError`] if the socket cannot be opened.
    pub(crate) fn connect(runtime: &Handle) -> Result<Self, NetlinkError> {
        Ok(Self(Socket(Opened::<Rtnetlink>::open(runtime)?.spawn())))
    }
}

impl Links for Rtnl {
    async fn add_eud_link(&self, link: PlacedVeth<'_>) -> Result<(), LinkError> {
        let ends = link.ends();
        let [node_end, eud_end] = ends;
        let peer = end(LinkMessageBuilder::<LinkUnspec>::new(), eud_end).build();
        let message = end(
            LinkMessageBuilder::<LinkVeth>::new_with_info_kind(InfoKind::Veth),
            node_end,
        )
        .set_info_data(InfoData::Veth(vec![InfoVeth::Peer(peer)]))
        .build();
        self.0
            .handle()
            .link()
            .add(message)
            .execute()
            .await
            .map_err(NetlinkError::from)?;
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
    async fn set_state(&self, end: Placed<'_, VethEnd>) -> Result<(), LinkError> {
        set_state(end).await
    }

    async fn detach_node(&self, node: &NetnsFd) -> Result<(), LinkError> {
        let socket = Socket::open_in(node).await?;
        socket.detach().await.map_err(LinkError::from)
    }

    async fn clear_node(&self, node: Placed<'_, &NodeBed>) -> Result<(), LinkError> {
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
}

/// The loopback, which every namespace has from its start.
const LOOPBACK: IfName = IfName::new("lo");

/// `builder` for the veth end `end`, made in its namespace, down.
fn end<T>(builder: LinkMessageBuilder<T>, end: Placed<'_, VethEnd>) -> LinkMessageBuilder<T> {
    let (end, netns) = end.into_parts();
    builder
        .name(end.name().as_str())
        .address(end.address().octets().to_vec())
        .setns_by_fd(netns.as_fd().as_raw_fd())
}

/// Gives `end` its IPv4 address, `ip`, over a connection made in its namespace.
async fn add_ip(end: Placed<'_, VethEnd>, ip: Ipv4Addr) -> Result<(), LinkError> {
    let (end, netns) = end.into_parts();
    let socket = Socket::open_in(netns).await?;
    socket.add_ip(end, ip).await.map_err(LinkError::from)
}

/// Brings `end` up or down as its state says, over a connection made in its namespace.
async fn set_state(end: Placed<'_, VethEnd>) -> Result<(), LinkError> {
    let (end, netns) = end.into_parts();
    let socket = Socket::open_in(netns).await?;
    socket.set_state(end).await.map_err(LinkError::from)
}

/// A link of a namespace, as a link dump reads it: its index, which the kernel never makes 0, and
/// its attributes.
#[derive(Debug)]
struct Link {
    index: IfIndex,
    attributes: Vec<LinkAttribute>,
}

impl Link {
    /// The link `message` describes; none for index 0, as the kernel numbers a namespace's links
    /// from 1.
    fn of(message: LinkMessage) -> Option<Self> {
        let index = IfIndex::try_from(message.header.index).ok()?;
        Some(Self {
            index,
            attributes: message.attributes,
        })
    }
}

/// An rtnetlink socket: its [`Connection`], whose task owns the socket and is aborted when this is
/// dropped (ADR-157). One opened in a node's or an EUD's namespace ([`Self::open_in`]) is taken by
/// what it does there, so its connection is aborted as that ends, an early error included.
#[derive(Debug)]
struct Socket(Connection<Rtnetlink>);

impl Socket {
    /// A socket in `netns`, made by a thread that entered the namespace and ends afterwards
    /// ([`in_netns`]); its connection runs on the current runtime.
    async fn open_in(netns: &NetnsFd) -> Result<Self, LinkError> {
        let opened = in_netns(&netns.entrance(), |runtime| {
            Opened::<Rtnetlink>::open(runtime).map_err(LinkError::from)
        })
        .await?;
        Ok(Self(opened.spawn()))
    }

    /// The handle requests go through.
    const fn handle(&self) -> &rtnetlink::Handle {
        self.0.handle()
    }

    /// Every link of its namespace.
    async fn links(&self) -> Result<Vec<Link>, NetlinkError> {
        Ok(self
            .handle()
            .link()
            .dump()
            .execute()
            .try_filter_map(async |message| Ok(Link::of(message)))
            .try_collect()
            .await?)
    }

    /// Takes every link of its namespace that has a master out of it.
    async fn detach(self) -> Result<(), NetlinkError> {
        for link in self.links().await? {
            // The attributes grow with the kernel's: `matches!` takes the one wanted.
            let enslaved = link
                .attributes
                .iter()
                .any(|attribute| matches!(attribute, LinkAttribute::Controller(_)));
            if !enslaved {
                continue;
            }
            let detached = LinkUnspec::new_with_ifindex(link.index.into()).nocontroller();
            let set = self.handle().link().set(detached.build()).execute().await;
            match set.map_err(NetlinkError::from) {
                // Gone since the dump: nothing left to take out.
                Ok(()) | Err(NetlinkError::Refused(GONE)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Removes every link of its namespace but the loopback and `eud`.
    async fn clear(self, eud: Option<VethEnd>) -> Result<(), NetlinkError> {
        let links = self.links().await?;
        let keep = |name: IfName| name == LOOPBACK || eud.is_some_and(|end| end.name() == name);
        for link in links {
            // The attributes grow with the kernel's: `if let` takes the one wanted.
            let named = link.attributes.iter().find_map(|attribute| {
                if let LinkAttribute::IfName(name) = attribute {
                    Some(name.as_str())
                } else {
                    None
                }
            });
            // A name that is no IfName is none the testbed made, so not one it keeps.
            if named
                .and_then(|name| IfName::try_from(name).ok())
                .is_some_and(keep)
            {
                continue;
            }
            let removed = self
                .handle()
                .link()
                .del_ifindex(link.index.into())
                .execute()
                .await;
            match removed.map_err(NetlinkError::from) {
                // Gone with one removed before it, such as a veth's peer.
                Ok(()) | Err(NetlinkError::Refused(GONE)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Gives `end` its IPv4 address, `ip`.
    async fn add_ip(self, end: VethEnd, ip: Ipv4Addr) -> Result<(), NetlinkError> {
        let link = self
            .handle()
            .link()
            .dump()
            .match_name(end.name().as_str())
            .execute()
            .try_next()
            .await?
            .and_then(Link::of)
            // A reply numbered 0, which the kernel never sends, names no link: as none at all.
            .ok_or(NetlinkError::NoReply)?;
        self.handle()
            .address()
            .add_ip(link.index.into(), IpAddr::V4(ip), end.prefix_length())
            .execute()
            .await?;
        Ok(())
    }

    /// Brings `end` up or down as its state says.
    async fn set_state(self, end: VethEnd) -> Result<(), NetlinkError> {
        let link = LinkUnspec::new_with_name(end.name().as_str());
        let link = match end.state() {
            LinkState::Up => link.up(),
            LinkState::Down => link.down(),
        };
        self.handle().link().set(link.build()).execute().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
