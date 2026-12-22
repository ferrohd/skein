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

use std::net::IpAddr;
use std::os::fd::{AsFd as _, AsRawFd as _};

use futures::TryStreamExt as _;
use nix::sched::{CloneFlags, setns};
use rtnetlink::packet_route::link::{InfoData, InfoKind, InfoVeth, LinkAttribute, LinkMessage};
use rtnetlink::{LinkMessageBuilder, LinkUnspec, LinkVeth};
use tokio::task::JoinHandle;

use super::netns::{NetnsFd, on_own_thread};
use super::plan::{EudVeth, LinkState, VethEnd};
use super::ports::{Links, NetlinkSocket, PortError};

/// The links port over rtnetlink.
#[derive(Debug)]
pub struct Rtnl {
    handle: rtnetlink::Handle,
    connection: JoinHandle<()>,
}

impl Rtnl {
    /// Opens the socket.
    ///
    /// # Errors
    /// [`PortError::Socket`] if the socket cannot be opened.
    pub fn connect() -> Result<Self, PortError> {
        let (connection, handle, _) =
            rtnetlink::new_connection().map_err(|e| PortError::Socket(NetlinkSocket::Route, e))?;
        Ok(Self {
            handle,
            connection: tokio::spawn(connection),
        })
    }
}

impl Drop for Rtnl {
    fn drop(&mut self) {
        self.connection.abort();
    }
}

impl Links for Rtnl {
    async fn add_eud_link(
        &mut self,
        link: EudVeth,
        node: &NetnsFd,
        eud: &NetnsFd,
    ) -> Result<(), PortError> {
        let ends = [(link.node_end(), node), (link.eud_end(), eud)];
        let [(node_end, node), (eud_end, eud)] = ends;
        let peer = end(LinkMessageBuilder::<LinkUnspec>::new(), eud_end, eud).build();
        let message = end(
            LinkMessageBuilder::<LinkVeth>::new_with_info_kind(InfoKind::Veth),
            node_end,
            node,
        )
        .set_info_data(InfoData::Veth(InfoVeth::Peer(peer)))
        .build();
        self.handle
            .link()
            .add(message)
            .execute()
            .await
            .map_err(refused)?;
        for (end, netns) in ends {
            if end.ip().is_some() {
                add_ip(end, netns).await?;
            }
        }
        for (end, netns) in ends {
            match end.state() {
                LinkState::Up => set_state(end, netns).await?,
                LinkState::Down => {}
            }
        }
        Ok(())
    }

    async fn set_state(&mut self, end: VethEnd, netns: &NetnsFd) -> Result<(), PortError> {
        set_state(end, netns).await
    }

    async fn clear_node(&mut self, node: &NetnsFd, eud: Option<VethEnd>) -> Result<(), PortError> {
        let (handle, connection) = connect_in(node).await?;
        let cleared = clear(&handle, eud).await;
        connection.abort();
        cleared?;
        match eud {
            Some(end) => set_state(end, node).await,
            None => Ok(()),
        }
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
        match handle.link().del(link.header.index).execute().await {
            Ok(()) => {}
            // Gone with one removed before it, such as a veth's peer.
            Err(rtnetlink::Error::NetlinkError(message))
                if message.to_io().raw_os_error() == Some(nix::libc::ENODEV) => {}
            Err(e) => return Err(refused(e)),
        }
    }
    Ok(())
}

/// `builder` for the veth end `end`, made in the namespace `netns`, down.
fn end<T>(builder: LinkMessageBuilder<T>, end: VethEnd, netns: &NetnsFd) -> LinkMessageBuilder<T> {
    builder
        .name(end.name().as_str())
        .address(end.address().octets().to_vec())
        .setns_by_fd(netns.as_fd().as_raw_fd())
}

/// Gives `end` its IPv4 address, over a connection made in its namespace `netns`.
async fn add_ip(end: VethEnd, netns: &NetnsFd) -> Result<(), PortError> {
    let Some(ip) = end.ip() else {
        return Ok(());
    };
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

/// Brings `end` up or down as its state says, over a connection made in its namespace `netns`.
async fn set_state(end: VethEnd, netns: &NetnsFd) -> Result<(), PortError> {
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
/// ends afterwards; the connection runs on the current runtime.
async fn connect_in(netns: &NetnsFd) -> Result<(rtnetlink::Handle, JoinHandle<()>), PortError> {
    let runtime = tokio::runtime::Handle::current();
    let name = netns.netns();
    let entered = move |source| PortError::Enter {
        netns: name,
        source,
    };
    // The thread outlives this borrow, so it enters through a descriptor of its own.
    let fd = netns.as_fd().try_clone_to_owned().map_err(entered)?;
    let (connection, handle, _) = on_own_thread(format!("netns {name}"), move || {
        setns(&fd, CloneFlags::CLONE_NEWNET).map_err(|errno| entered(errno.into()))?;
        // The socket registers with the runtime's reactor.
        let _entered = runtime.enter();
        rtnetlink::new_connection().map_err(|e| PortError::Socket(NetlinkSocket::Route, e))
    })
    .await?;
    Ok((handle, tokio::spawn(connection)))
}
