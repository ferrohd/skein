// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! hwsim radios over generic netlink (ADR-090, ADR-093): created with `HWSIM_CMD_NEW_RADIO`, moved
//! with nl80211's `NL80211_CMD_SET_WIPHY_NETNS`. Numbers are those of the kernel's
//! `drivers/net/wireless/virtual/mac80211_hwsim.h` (the patched module's, ADR-088) and
//! `include/uapi/linux/nl80211.h`: each is a constant whose doc comment starts with its C name, and
//! `checks.header-numbers` asserts it against linux-skein's headers. A radio's `card_max` comes
//! from nl80211's wiphy dump, sent on the same socket with `wl-nl80211`'s messages (ADR-105).
//!
//! Every radio is created to be destroyed when the socket that created it closes
//! (`HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE`), wherever the radio is then: hwsim destroys the radios of
//! a released socket's port that were created in the socket's namespace (`remove_user_radios`),
//! and a radio moved into a node's namespace keeps the netgroup of the one it was created in. Each
//! node has a socket of its own (ADR-108), so a power-off destroys that node's radios alone
//! ([`RadioPower::destroy`]); a radio cannot be deleted by name from simhost's namespace once it left
//! it (`hwsim_del_radio_nl`). [`Genl::destroy_all`] closes every socket, all at once (ADR-158), and
//! so does the kernel if skein-sim dies, so a run leaves no radios behind.
//!
//! The kernel releases a socket in the close(2) of its last descriptor, and hwsim destroys its
//! radios right there (`netlink_release`, `remove_user_radios`): it unregisters each radio and
//! waits for its interfaces' last references. While an interface is still in `bat0`, batman-adv
//! holds one for a second more: about 1.3 s per radio, 2.64–2.71 s for a node's two (measured in
//! the VM test `sim-power`, 2026-12-25, #539). Out of `bat0` first, as a power-off's clear takes
//! them (`LinkEvents::detach_node`), both go in 55–66 ms (2026-12-26, #540). Either way that is
//! the kernel's work, so a socket's last descriptor is a duplicate that its close releases on a
//! blocking thread, and waits for: the radios are gone when the close returns (ADR-093), and the
//! runtime's thread, the play loop's, goes on meanwhile (ADR-108 item 7). A release whose close is
//! dropped before it ends, as a clear is when the play ends during it, is waited for by
//! [`Genl::destroy_all`]: the radios still go before the namespaces (ADR-093 item 5).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io;
use std::mem;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use futures::future::join_all;
use skein_common::identity::{MacAddress, NodeId, WIPHY_PERMANENT_ADDRESS, WIPHYS_DIR};
use skein_common::radio::{Khz, TxLevel};
use tokio::runtime::Handle;
use tokio::task::{JoinError, JoinHandle};
use tracing::Span;

use super::lock;
use super::plan::{Netns, Radio};
use super::ports::{FileAction, FileError, InNetns, Placed, RadioError, RadioPower, Radios};
use skein_netlink::genl::{Attribute, AttributeType, Command, Family, Message, acknowledged};
use skein_netlink::nl80211::{Wiphy, move_wiphy, wiphy_dump};
use skein_netlink::{Connection, GenericHandle, GenericNetlink, NetlinkError, Opened};

/// hwsim's generic netlink family and its version (`hwsim_genl_family`).
const HWSIM_FAMILY: &str = "MAC80211_HWSIM";
const HWSIM_VERSION: u8 = 1;
/// `HWSIM_CMD_NEW_RADIO`.
const HWSIM_CMD_NEW_RADIO: Command<Hwsim> = Command::new(4, "HWSIM_CMD_NEW_RADIO");
/// `HWSIM_ATTR_CHANNELS` (u32).
const HWSIM_ATTR_CHANNELS: AttributeType<Hwsim> = AttributeType::new(9, "HWSIM_ATTR_CHANNELS");
/// `HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE` (flag).
const HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE: AttributeType<Hwsim> =
    AttributeType::new(16, "HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE");
/// `HWSIM_ATTR_RADIO_NAME` (string).
const HWSIM_ATTR_RADIO_NAME: AttributeType<Hwsim> = AttributeType::new(17, "HWSIM_ATTR_RADIO_NAME");
/// `HWSIM_ATTR_NO_VIF` (flag).
const HWSIM_ATTR_NO_VIF: AttributeType<Hwsim> = AttributeType::new(18, "HWSIM_ATTR_NO_VIF");
/// `HWSIM_ATTR_PERM_ADDR` (6 bytes).
const HWSIM_ATTR_PERM_ADDR: AttributeType<Hwsim> = AttributeType::new(22, "HWSIM_ATTR_PERM_ADDR");

/// Channels of each radio: one, so no channel contexts, which hwsim's radar simulation needs
/// (08 §2.2). Sent rather than left to the module's `channels` parameter.
const CHANNELS: u32 = 1;

/// The file of a wiphy's directory in [`WIPHYS_DIR`] that holds its index, which nl80211 names it
/// by: a decimal number and a newline (`SHOW_FMT(index, "%d", wiphy_idx)`, `net/wireless/sysfs.c`).
const WIPHY_INDEX: &str = "index";

/// A radio [`Genl`] created, still in simhost's namespace: its wiphy index, which
/// [`Radios::move_to`] moves it by into its node's namespace.
#[derive(Debug)]
pub(crate) struct NewRadio {
    radio: Radio,
    wiphy: Wiphy,
}

impl InNetns for NewRadio {
    fn netns(&self) -> Netns {
        self.radio.netns()
    }
}

/// `MAC80211_HWSIM`.
#[derive(Debug)]
struct Hwsim;

impl Family for Hwsim {
    const NAME: &'static str = HWSIM_FAMILY;
    const VERSION: u8 = HWSIM_VERSION;
}

/// `HWSIM_CMD_NEW_RADIO` for `radio`: its name and permanent address, one channel, no default
/// interface (the node creates its own, as `skein-radiod` does), destroyed with the socket.
fn new_radio(radio: Radio) -> Message<Hwsim> {
    Message::new(
        HWSIM_CMD_NEW_RADIO,
        vec![
            Attribute::text(HWSIM_ATTR_RADIO_NAME, &radio.to_string()),
            Attribute::mac(HWSIM_ATTR_PERM_ADDR, radio.address()),
            Attribute::u32(HWSIM_ATTR_CHANNELS, CHANNELS),
            Attribute::flag(HWSIM_ATTR_NO_VIF),
            Attribute::flag(HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE),
        ],
    )
}

/// The radios port over generic netlink: a socket for hwsim and nl80211 per node, opened with its
/// node's first radio, its connection run on the port's runtime. A node's radios live as long as
/// its socket does. The sockets are behind a lock held for no request, so one node's radios are
/// made or destroyed while another's are.
#[derive(Debug)]
pub(crate) struct Genl {
    runtime: Handle,
    sockets: Mutex<BTreeMap<NodeId, Socket>>,
    /// The releases whose close was dropped before they ended ([`Release`]), which
    /// [`Genl::destroy_all`] waits for.
    cut: Mutex<Vec<JoinHandle<()>>>,
}

/// A generic netlink socket: its [`Connection`], whose task owns the socket and is aborted when
/// this is dropped, and the socket's last descriptor.
///
/// Dropped without [`Socket::close`], the socket is released on the runtime's thread, where this or
/// the connection's task is dropped: only a testbed dropped without its removal, or a panic, does
/// that, and never during the play, which borrows the testbed.
#[derive(Debug)]
struct Socket {
    connection: Connection<GenericNetlink>,
    /// A duplicate of the connection's descriptor, closed after it: the socket's release happens in
    /// this one's close(2), which [`Socket::close`] does on a blocking thread.
    last: OwnedFd,
}

impl Genl {
    /// The radios port whose sockets' connections run on `runtime`.
    #[must_use]
    pub(crate) fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            sockets: Mutex::default(),
            cut: Mutex::default(),
        }
    }

    /// The sockets, locked ([`lock()`]): a socket is put in or taken out in one step.
    fn sockets(&self) -> MutexGuard<'_, BTreeMap<NodeId, Socket>> {
        lock(&self.sockets)
    }

    /// A handle to the socket of `node`'s radios, opened if it is not; its clones share the
    /// socket.
    fn socket(&self, node: NodeId) -> Result<GenericHandle, RadioError> {
        let mut sockets = self.sockets();
        let socket = match sockets.entry(node) {
            Entry::Occupied(socket) => socket.into_mut(),
            Entry::Vacant(free) => free.insert(Socket::open(&self.runtime)?),
        };
        Ok(socket.connection.handle().clone())
    }
}

impl Socket {
    /// Opens a socket, its connection run on `runtime`.
    fn open(runtime: &Handle) -> Result<Self, NetlinkError> {
        let mut opened = Opened::<GenericNetlink>::open(runtime)?;
        // Every request gets its acknowledgement: the first radio's ID is 0, so `NEW_RADIO`'s ack
        // is a plain one, which netlink-proto would otherwise drop (measured in the VM test
        // `sim-testbed`, 2026-12-20).
        opened.forward_acks();
        let last = opened.duplicate_fd()?;
        Ok(Self {
            connection: opened.spawn(),
            last,
        })
    }

    /// Closes the socket; hwsim then destroys every radio made through it, wherever it is, before
    /// this returns (ADR-093). The kernel's work runs on a blocking thread, in the current span.
    ///
    /// Dropped before it returns, as a clear is when the play ends during it, the socket is still
    /// released: on the blocking thread if the release began, which then runs to its end and
    /// [`Genl::destroy_all`] waits for ([`Release`]), else on the runtime's thread, where the clear
    /// or the connection's task is dropped.
    async fn close(self, cut: &Mutex<Vec<JoinHandle<()>>>) -> Result<(), RadioError> {
        let Self { connection, last } = self;
        // The connection's descriptor closes with the connection, which owns it; the close returns
        // once the connection is gone (ADR-157), so that `last` is the socket's last descriptor.
        let closed = connection.close().await;
        let released = Release::spawn(last, cut).ended().await;
        closed?;
        released.map_err(RadioError::Task)
    }
}

/// A socket's release, the close(2) of its last descriptor on a blocking thread, which runs to its
/// end whatever becomes of the close that waits for it. Dropped before it ends, as a clear is when
/// the play ends during it, it leaves its task in `cut` for [`Genl::destroy_all`] to wait for, so
/// the radios go before the namespaces and while the run holds its lock (ADR-093 item 5).
#[derive(Debug)]
struct Release<'g> {
    task: Option<JoinHandle<()>>,
    cut: &'g Mutex<Vec<JoinHandle<()>>>,
}

impl<'g> Release<'g> {
    /// Releases the socket whose last descriptor is `last`, on a blocking thread, in the current
    /// span, as S2.44's `fs::blocking` (#511) runs its work; that keeps no handle for `cut`.
    fn spawn(last: OwnedFd, cut: &'g Mutex<Vec<JoinHandle<()>>>) -> Self {
        let span = Span::current();
        let task = tokio::task::spawn_blocking(move || span.in_scope(|| drop(last)));
        Self {
            task: Some(task),
            cut,
        }
    }

    /// Waits for the release to end.
    async fn ended(mut self) -> Result<(), JoinError> {
        match &mut self.task {
            Some(task) => task.await,
            // Only the drop takes the task.
            None => Ok(()),
        }
    }
}

impl Drop for Release<'_> {
    fn drop(&mut self) {
        if let Some(task) = self.task.take()
            && !task.is_finished()
        {
            // A panic while they were locked left them whole (`lock`): a task is pushed in one
            // step.
            lock(self.cut).push(task);
        }
    }
}

impl Radios for Genl {
    type Created = NewRadio;

    async fn create(&self, radio: Radio) -> Result<NewRadio, RadioError> {
        acknowledged(&self.socket(radio.node())?, new_radio(radio)).await?;
        // The kernel names a radio whose name is taken `phy<N>` without an error, so the radio of
        // this name must be the one just made: it has this radio's address. It is still in
        // skein-sim's namespace, whose wiphys skein-sim's sysfs lists.
        let dir = Path::new(WIPHYS_DIR).join(radio.to_string());
        let address = match read(&dir.join(WIPHY_PERMANENT_ADDRESS)).await {
            Ok(address) => address,
            Err(FileError { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Err(RadioError::NameTaken(radio));
            }
            Err(e) => return Err(e.into()),
        };
        if address.parse::<MacAddress>().ok() != Some(radio.address()) {
            return Err(RadioError::NameTaken(radio));
        }
        let path = dir.join(WIPHY_INDEX);
        let text = read(&path).await?;
        match text.parse() {
            Ok(wiphy) => Ok(NewRadio { radio, wiphy }),
            Err(source) => Err(RadioError::WiphyIndex { path, text, source }),
        }
    }

    async fn card_max(&self, radio: &NewRadio, frequency: Khz) -> Result<TxLevel, RadioError> {
        let dump = wiphy_dump(&self.socket(radio.radio.node())?, radio.wiphy).await?;
        dump.card_max(frequency)
            .map_err(|reason| RadioError::NoCardMax {
                radio: radio.radio,
                frequency,
                reason,
            })
    }

    async fn move_to(&self, radio: Placed<'_, NewRadio>) -> Result<(), RadioError> {
        let (radio, into) = radio.into_parts();
        let handle = self.socket(radio.radio.node())?;
        move_wiphy(&handle, radio.wiphy, into.as_fd()).await?;
        Ok(())
    }

    async fn destroy_all(self) -> Result<(), RadioError> {
        let Self {
            runtime: _,
            sockets,
            cut,
        } = self;
        let sockets = mem::take(&mut *lock(&sockets));
        // Every socket is closed, all at once, as their releases' waits in the kernel overlap
        // (ADR-158), even after one fails; then every release a dropped close left is waited for.
        // The first failure, in node order, is reported.
        let closes = sockets.into_values().map(|socket| socket.close(&cut));
        let mut failed: Result<(), RadioError> = join_all(closes).await.into_iter().collect();
        // Taken out first: no lock is held over a wait.
        let left = mem::take(&mut *lock(&cut));
        for release in left {
            let released = release.await.map_err(RadioError::Task);
            if failed.is_ok() {
                failed = released;
            }
        }
        failed
    }
}

impl RadioPower for Genl {
    async fn destroy(&self, node: NodeId) -> Result<(), RadioError> {
        // Taken out before the wait, so the lock is not held for it.
        let socket = self.sockets().remove(&node);
        match socket {
            Some(socket) => socket.close(&self.cut).await,
            None => Ok(()),
        }
    }
}

/// A kernel file's content, without the trailing newline.
async fn read(path: &Path) -> Result<String, FileError> {
    tokio::fs::read_to_string(path)
        .await
        .map(|text| text.trim_end().to_owned())
        .map_err(|e| FileError::new(FileAction::Read, path, e))
}

#[cfg(test)]
mod tests;
