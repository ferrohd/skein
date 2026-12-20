// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! EUD links over rtnetlink: one `RTM_NEWLINK` makes the veth pair with each end already in its
//! namespace, named and addressed (as `ip link add … netns … type veth peer … netns …`), so the
//! ends' names never meet in simhost's namespace.
//!
//! An end that is to be up is brought up afterwards, from its own namespace: while the pair is being
//! made its peer is not linked yet, so opening it fails (`veth_open`: `ENOTCONN`), and moving a
//! device into a namespace closes it. A netlink socket stays in the namespace it was made in, so a
//! thread that entered the namespace makes one.

use std::io;
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};

use nix::sched::{CloneFlags, setns};

use rtnetlink::packet_route::link::{InfoData, InfoKind, InfoVeth};
use rtnetlink::{LinkMessageBuilder, LinkUnspec, LinkVeth};
use tokio::fs::File;
use tokio::task::JoinHandle;

use super::netns;
use super::plan::{EudVeth, VethEnd};
use super::ports::{Links, PortError};

/// The links port over rtnetlink.
#[derive(Debug)]
pub struct Rtnl {
    handle: rtnetlink::Handle,
    connection: JoinHandle<()>,
    netns_dir: PathBuf,
}

impl Rtnl {
    /// Opens the socket; the namespaces links go into are in `netns_dir`.
    ///
    /// # Errors
    /// [`PortError::Io`] if the socket cannot be opened.
    pub fn connect(netns_dir: &Path) -> Result<Self, PortError> {
        let (connection, handle, _) = rtnetlink::new_connection()
            .map_err(|e| PortError::io("opening an rtnetlink socket", e))?;
        Ok(Self {
            handle,
            connection: tokio::spawn(connection),
            netns_dir: netns_dir.to_owned(),
        })
    }

    async fn open(&self, end: &VethEnd) -> Result<File, PortError> {
        let path = netns::path(&self.netns_dir, end.netns);
        File::open(&path)
            .await
            .map_err(|e| PortError::io(format!("opening {}", path.display()), e))
    }
}

impl Drop for Rtnl {
    fn drop(&mut self) {
        self.connection.abort();
    }
}

impl Links for Rtnl {
    async fn add_eud_link(&mut self, link: EudVeth) -> Result<(), PortError> {
        let (node, eud) = (link.node_end(), link.eud_end());
        let node_netns = self.open(&node).await?;
        let eud_netns = self.open(&eud).await?;
        let peer = end(LinkMessageBuilder::<LinkUnspec>::new(), &eud, &eud_netns).build();
        let message = end(
            LinkMessageBuilder::<LinkVeth>::new_with_info_kind(InfoKind::Veth),
            &node,
            &node_netns,
        )
        .set_info_data(InfoData::Veth(InfoVeth::Peer(peer)))
        .build();
        self.handle
            .link()
            .add(message)
            .execute()
            .await
            .map_err(refused)?;
        for end in [node, eud].into_iter().filter(|end| end.up) {
            let path = netns::path(&self.netns_dir, end.netns);
            let (handle, connection) = connect_in(path).await?;
            let up = handle
                .link()
                .set(LinkUnspec::new_with_name(end.name).up().build())
                .execute()
                .await;
            connection.abort();
            up.map_err(refused)?;
        }
        Ok(())
    }
}

/// `builder` for the veth end `end`, made in the namespace open as `netns`, down.
fn end<T>(builder: LinkMessageBuilder<T>, end: &VethEnd, netns: &File) -> LinkMessageBuilder<T> {
    builder
        .name(end.name)
        .address(end.address.octets().to_vec())
        .setns_by_fd(netns.as_raw_fd())
}

fn refused(e: rtnetlink::Error) -> PortError {
    if let rtnetlink::Error::NetlinkError(message) = &e {
        PortError::Refused(message.to_io())
    } else {
        PortError::Netlink(Box::new(e))
    }
}

/// An rtnetlink connection in the namespace of the file `path`, its socket made by a thread that
/// entered the namespace and ends afterwards; the connection runs on the current runtime.
async fn connect_in(path: PathBuf) -> Result<(rtnetlink::Handle, JoinHandle<()>), PortError> {
    let runtime = tokio::runtime::Handle::current();
    let failed = |what: &str, e: io::Error| PortError::io(format!("{what} {}", path.display()), e);
    let made = {
        let path = path.clone();
        tokio::task::spawn_blocking(move || {
            std::thread::spawn(move || {
                let file = std::fs::File::open(&path)?;
                setns(&file, CloneFlags::CLONE_NEWNET)?;
                // The socket registers with the runtime's reactor.
                let _entered = runtime.enter();
                rtnetlink::new_connection()
            })
            .join()
        })
        .await
        .map_err(PortError::Task)?
    };
    #[expect(
        clippy::map_err_ignore,
        reason = "a thread's panic payload is not an error; the panic hook has printed it"
    )]
    let (connection, handle, _) = made
        .map_err(|_| failed("connecting in", io::Error::other("its thread panicked")))?
        .map_err(|e| failed("connecting in", e))?;
    Ok((handle, tokio::spawn(connection)))
}
