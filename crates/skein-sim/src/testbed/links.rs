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

use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsFd as _, AsRawFd as _};

use futures::TryStreamExt as _;
use rtnetlink::packet_route::link::{InfoData, InfoKind, InfoVeth, LinkAttribute, LinkMessage};
use rtnetlink::{LinkMessageBuilder, LinkUnspec, LinkVeth};
use tokio::task::JoinHandle;

use super::netns::{Entrance, NetnsFd, Placed, PlacedVeth, in_netns};
use super::plan::{LinkState, NodeBed, VethEnd};
use super::ports::{LinkEvents, Links, NetlinkSocket, PortError};

/// The links port over rtnetlink.
#[derive(Debug)]
pub(crate) struct Rtnl {
    handle: rtnetlink::Handle,
    connection: JoinHandle<()>,
}

impl Rtnl {
    /// Opens the socket.
    ///
    /// # Errors
    /// [`PortError::Socket`] if the socket cannot be opened.
    pub(crate) fn connect() -> Result<Self, PortError> {
        let (connection, handle, _) =
            rtnetlink::new_connection().map_err(|e| PortError::Socket(NetlinkSocket::Route, e))?;
        Ok(Self {
            handle,
            connection: tokio::spawn(super::probe::Probed::new(
                "rtnl-main".to_owned(),
                false,
                connection,
            )),
        })
    }
}

impl Drop for Rtnl {
    fn drop(&mut self) {
        self.connection.abort();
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
        self.handle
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
        let began = std::time::Instant::now();
        let (handle, connection) = connect_in(node.netns()).await?;
        super::probe::took("clear-node", "connect_in", began);
        let began = std::time::Instant::now();
        let cleared = clear(&handle, eud.map(|end| *end.get())).await;
        super::probe::took("clear-node", "clear (dump + dels)", began);
        connection.abort();
        cleared?;
        let began = std::time::Instant::now();
        let set = match eud {
            Some(end) => set_state(end).await,
            None => Ok(()),
        };
        super::probe::took("clear-node", "set_state(eud port)", began);
        set
    }
}

/// The loopback, which every namespace has from its start.
const LOOPBACK: &str = "lo";

/// Removes every link of `handle`'s namespace but the loopback and `eud`.
async fn clear(handle: &rtnetlink::Handle, eud: Option<VethEnd>) -> Result<(), PortError> {
    let links: Vec<LinkMessage> = handle
        .link()
        .get()
        .execute()
        .try_collect()
        .await
        .map_err(refused)?;
    let keep = |name: &str| name == LOOPBACK || eud.is_some_and(|end| end.name().as_str() == name);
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
        let what = format!("del {}", named.unwrap_or("?"));
        let began = std::time::Instant::now();
        let deleted = handle.link().del(link.header.index).execute().await;
        super::probe::took("clear-node", &what, began);
        match deleted {
            Ok(()) => {}
            // Gone with one removed before it, such as a veth's peer.
            Err(rtnetlink::Error::NetlinkError(message))
                if message.to_io().raw_os_error() == Some(nix::libc::ENODEV) => {}
            Err(e) => return Err(refused(e)),
        }
    }
    Ok(())
}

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
    let (handle, connection) = connect_in(netns).await?;
    let added = async {
        let link = handle
            .link()
            .get()
            .match_name(end.name().as_str().to_owned())
            .execute()
            .try_next()
            .await
            .map_err(refused)?
            .ok_or(PortError::NoReply)?;
        handle
            .address()
            .add(link.header.index, IpAddr::V4(ip), end.prefix_length())
            .execute()
            .await
            .map_err(refused)
    }
    .await;
    connection.abort();
    added
}

/// Brings `end` up or down as its state says, over a connection made in its namespace.
async fn set_state(end: Placed<'_, VethEnd>) -> Result<(), PortError> {
    let (end, netns) = end.into_parts();
    let (handle, connection) = connect_in(netns).await?;
    let link = LinkUnspec::new_with_name(end.name().as_str());
    let link = match end.state() {
        LinkState::Up => link.up(),
        LinkState::Down => link.down(),
    };
    let set = handle.link().set(link.build()).execute().await;
    connection.abort();
    set.map_err(refused)
}

fn refused(e: rtnetlink::Error) -> PortError {
    if let rtnetlink::Error::NetlinkError(message) = &e {
        PortError::Refused(message.to_io())
    } else {
        PortError::Rtnetlink(e)
    }
}

/// An rtnetlink connection in `netns`, its socket made by a thread that entered the namespace and
/// ends afterwards ([`in_netns`]); the connection runs on the current runtime.
async fn connect_in(netns: &NetnsFd) -> Result<(rtnetlink::Handle, JoinHandle<()>), PortError> {
    let (connection, handle, _) = in_netns(Entrance::Held(netns), || {
        rtnetlink::new_connection().map_err(|e| PortError::Socket(NetlinkSocket::Route, e))
    })
    .await?;
    // PROBE (#539): its polls (each request's sendmsg) and its drop (close(2)).
    let label = format!("rtnl-connection netns={}", netns.netns());
    Ok((
        handle,
        tokio::spawn(super::probe::Probed::new(label, false, connection)),
    ))
}
