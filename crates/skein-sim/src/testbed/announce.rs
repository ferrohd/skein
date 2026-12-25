// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! EUDs announce themselves (ADR-132), as their DHCP traffic will once nodes serve it (S3.11), so
//! the mesh knows each EUD before any flow: batman-adv's translation table (TT) its MAC, every
//! node's distributed ARP table (DAT) its IPv4 address.
//!
//! An announcement is a gratuitous ARP reply from the EUD's end (RFC 5944 §4.6): to Ethernet's
//! broadcast address, sender and target both the EUD. Its node's bridge hands it to `bat0`, whose
//! TT learns the EUD's MAC and puts it in the node's next OGM; batman floods it, and every other
//! node's DAT takes the EUD's address from it. Not a request: batman holds a broadcast ARP request
//! back for DAT, then drops it if DAT has its target, which an announcement's own address is by
//! then (`batadv_dat_drop_broadcast_packet`), so a request never leaves its node.
//!
//! From the run's t = 0, when every container has booted and so every node's `bat0` and `br0`
//! exist, each EUD announces itself every [`PERIOD`] until it has been heard: until it announced
//! itself while its node's TT already held its MAC. batman's bridge loop avoidance drops every
//! broadcast from the bridge, an announcement too, for about 30 s after `bat0` starts (#164), and
//! does so before the TT learns its source; once the TT holds the MAC that wait is over, so that
//! announcement reaches the mesh. An EUD whose node's TT loses it again announces itself again:
//! after its node's power-off and boot, whose `bat0` is new, or a silence the TT times out. An EUD
//! unplugged sends nothing (its end is down) and tries again each period, so an `eud_attach`
//! needs nothing of the play.
//!
//! The announcer runs with the run's recorders, from t = 0 until they stop; it never fails a run:
//! what goes wrong is counted by kind and logged once a minute, as the metrics' dumps are
//! (ADR-111 item 7).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::convert::Infallible;
use std::future::{self, Future};
use std::mem::{offset_of, size_of};
use std::net::Ipv4Addr;
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use nix::errno::Errno;
use nix::sys::socket::{self, AddressFamily, MsgFlags, SockFlag, SockType};
use skein_common::identity::{MacAddress, NodeId};
use thiserror::Error;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{debug, info};
use zerocopy::byteorder::network_endian::U16;
use zerocopy::{Immutable, IntoBytes, KnownLayout, Unaligned};

use super::events::PlayError;
use super::metrics::{NetnsState, NetnsStates, NodeStates as _, ScrapeError};
use super::netns::{Entrance, in_netns};
use super::plan::{EudVeth, Netns, eud_address};
use super::ports::{Announced, Announcements, PortError};
use super::recorder::{ByKind, Counted, Recorder, Recording};
use super::wire::{ETH_ALEN, Ethernet, IN_ADDR, IPV4};

/// How often an EUD announces itself until it has been heard: batman-adv's `orig_interval`
/// (1000 ms, 04 §5). A client the TT learns goes out in its node's next OGM, so announcing more
/// often would reach no other node sooner.
pub(crate) const PERIOD: Duration = Duration::from_millis(1000);

/// The problems are logged once a minute (ADR-111 item 7): every 60 periods of [`PERIOD`].
const PROBLEMS_LOGGED_EVERY: u32 = 60;

/// `ETH_P_ARP` (`include/uapi/linux/if_ether.h`): ARP's `EtherType`.
const ARP: u16 = 0x0806;
/// `ARPHRD_ETHER` (`include/uapi/linux/if_arp.h`): ARP's hardware type of Ethernet.
const ARPHRD_ETHER: u16 = 1;
/// `ARPOP_REPLY` (`include/uapi/linux/if_arp.h`).
const ARPOP_REPLY: u16 = 2;
/// `ETH_ALEN` (`include/uapi/linux/if_ether.h`): ARP's hardware address length of Ethernet, a
/// MAC's bytes.
const HARDWARE_LEN: u8 = 6;
/// ARP's protocol address length of IPv4, an address's bytes (RFC 826).
const PROTOCOL_LEN: u8 = 4;
/// `sizeof(struct arphdr)` (`include/uapi/linux/if_arp.h`): ARP's types, lengths and operation,
/// before its addresses.
const ARP_HEADER: usize = 8;
/// Ethernet's broadcast address.
const BROADCAST: [u8; ETH_ALEN] = [0xff; ETH_ALEN];

/// ARP of IPv4 over Ethernet (RFC 826): `struct arphdr`, then the sender's and the target's
/// addresses.
#[derive(Debug, IntoBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Arp {
    hardware: U16,
    protocol: U16,
    hardware_len: u8,
    protocol_len: u8,
    operation: U16,
    sender_mac: [u8; ETH_ALEN],
    sender_ip: [u8; IN_ADDR],
    target_mac: [u8; ETH_ALEN],
    target_ip: [u8; IN_ADDR],
}

/// An announcement: its Ethernet header, then ARP.
#[derive(Debug, IntoBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Announcement {
    ethernet: Ethernet,
    arp: Arp,
}

/// An announcement's bytes: an Ethernet header (14) and an ARP packet of IPv4 over Ethernet (28,
/// RFC 826).
pub(crate) const ANNOUNCEMENT_LEN: usize = 42;

// ARP's addresses come after `struct arphdr`, and the whole is an announcement's bytes.
const _: () = {
    assert!(offset_of!(Arp, sender_mac) == ARP_HEADER);
    assert!(size_of::<Announcement>() == ANNOUNCEMENT_LEN);
};

/// The gratuitous ARP reply by which the EUD at `mac` and `ip` announces itself (RFC 5944 §4.6):
/// to Ethernet's broadcast address, its sender and its target both `mac` and `ip`.
#[must_use]
pub(crate) fn announcement(mac: MacAddress, ip: Ipv4Addr) -> Vec<u8> {
    let mac = mac.octets();
    let ip = ip.octets();
    Announcement {
        ethernet: Ethernet::new(BROADCAST, mac, ARP),
        arp: Arp {
            hardware: U16::new(ARPHRD_ETHER),
            protocol: U16::new(IPV4),
            hardware_len: HARDWARE_LEN,
            protocol_len: PROTOCOL_LEN,
            operation: U16::new(ARPOP_REPLY),
            sender_mac: mac,
            sender_ip: ip,
            target_mac: mac,
            target_ip: ip,
        },
    }
    .as_bytes()
    .to_vec()
}

/// Whether an EUD has been heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    /// Not yet, or no longer: its node's TT lacks it, or held it only since its last announcement.
    No,
    /// It announced itself while its node's TT held its MAC, so past batman's wait (ADR-132).
    Yes,
}

/// What an EUD does in a period, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    /// It announces itself: its node's TT lacks it.
    Unknown,
    /// It announces itself once more: its node's TT learnt it since its last announcement, so
    /// this one passes batman's wait.
    Learnt,
    /// It is quiet: it has been heard, and its node's TT still holds it.
    Heard,
}

impl Turn {
    /// The turn of an EUD that is `heard`, whose node's TT holds its MAC or not (`held`).
    const fn of(heard: Heard, held: bool) -> Self {
        match (heard, held) {
            (Heard::No | Heard::Yes, false) => Self::Unknown,
            (Heard::No, true) => Self::Learnt,
            (Heard::Yes, true) => Self::Heard,
        }
    }

    /// Whether the EUD is heard after this turn's announcement came to `sent`, if it made one.
    const fn heard(self, sent: Option<Announced>) -> Heard {
        match (self, sent) {
            (Self::Heard, _) | (Self::Learnt, Some(Announced::Sent)) => Heard::Yes,
            (Self::Unknown, _) | (Self::Learnt, None | Some(Announced::Unplugged)) => Heard::No,
        }
    }

    /// Whether it announces.
    const fn announces(self) -> bool {
        match self {
            Self::Unknown | Self::Learnt => true,
            Self::Heard => false,
        }
    }
}

/// An EUD as the announcer keeps it: its link, whether it has been heard, and its announcements
/// since it last was.
#[derive(Debug)]
struct Eud {
    link: EudVeth,
    heard: Heard,
    sent: u32,
}

/// Announces `euds` with `port` from `start`, the run's t = 0, and every [`PERIOD`] after, each
/// until it has been heard; again whenever its node's TT loses it. Never returns: its problems are
/// counted and logged once a minute.
pub(crate) async fn announce<A: Announcements>(
    mut port: A,
    euds: Vec<EudVeth>,
    start: Instant,
) -> Infallible {
    let mut euds: Vec<Eud> = euds
        .into_iter()
        .map(|link| Eud {
            link,
            heard: Heard::No,
            sent: 0,
        })
        .collect();
    let mut ticks = tokio::time::interval_at(start, PERIOD);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // Dropped with the work when the recorders stop, which logs the problems left.
    let mut problems = ByKind::<AnnounceProblem>::new(PROBLEMS_LOGGED_EVERY);
    loop {
        ticks.tick().await;
        for eud in &mut euds {
            if let Err(problem) = turn(&mut port, eud, start).await {
                problems.add(problem);
            }
        }
        problems.tick();
    }
}

/// One period of `eud`: its node's TT read, its announcement if its turn says so.
async fn turn<A: Announcements>(
    port: &mut A,
    eud: &mut Eud,
    start: Instant,
) -> Result<(), AnnounceProblem> {
    let node = eud.link.node();
    let held = port.holds(eud.link).await?;
    let turn = Turn::of(eud.heard, held);
    let sent = if turn.announces() {
        let sent = port
            .announce(eud.link)
            .await
            .map_err(|source| AnnounceProblem::Send { node, source })?;
        if sent == Announced::Sent {
            eud.sent = eud.sent.saturating_add(1);
        }
        debug!(%node, ?turn, ?sent, "EUD announcement");
        Some(sent)
    } else {
        None
    };
    let heard = turn.heard(sent);
    if heard == Heard::Yes && eud.heard == Heard::No {
        let t = Instant::now().saturating_duration_since(start);
        info!(
            %node,
            announcements = eud.sent,
            t_s = t.as_secs_f64(),
            "EUD heard: its node's translation table holds it, and it announced itself past batman's wait"
        );
        eud.sent = 0;
    }
    eud.heard = heard;
    Ok(())
}

/// What went wrong in a period of one EUD: counted, and logged once a minute.
#[derive(Debug, Error)]
pub(crate) enum AnnounceProblem {
    /// Its node's state could not be opened in its namespace.
    #[error("opening node {node}'s state")]
    Open {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: PortError,
    },
    /// Its node's translation table could not be read.
    #[error("reading node {node}'s translation table")]
    Table {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: ScrapeError,
    },
    /// Its announcement could not be sent.
    #[error("announcing node {node}'s EUD")]
    Send {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: PortError,
    },
}

impl AnnounceProblem {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Open { .. } => "announce-open",
            Self::Table { .. } => "announce-table",
            Self::Send { .. } => "announce-send",
        }
    }
}

impl Counted for AnnounceProblem {
    const LOGGED_AS: &'static str = "EUD announcements that failed in the last minute";

    fn kind(&self) -> &'static str {
        Self::kind(self)
    }
}

/// The announcements on simhost: the nodes' TTs over netlink from their namespaces (as the metrics
/// read them, ADR-111), each node's state opened when first needed; the announcements from packet
/// sockets made in the EUDs' namespaces under `dir`, `/run/netns`.
#[derive(Debug)]
pub(crate) struct NetnsAnnouncements {
    dir: PathBuf,
    states: NetnsStates,
    opened: BTreeMap<NodeId, NetnsState>,
}

impl NetnsAnnouncements {
    /// The announcements of the namespaces under `dir`.
    #[must_use]
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            states: NetnsStates::new(dir),
            opened: BTreeMap::new(),
        }
    }
}

impl Announcements for NetnsAnnouncements {
    async fn holds(&mut self, eud: EudVeth) -> Result<bool, AnnounceProblem> {
        let node = eud.node();
        let state = match self.opened.entry(node) {
            Entry::Occupied(opened) => opened.into_mut(),
            Entry::Vacant(vacant) => {
                let opened = self
                    .states
                    .open(node)
                    .await
                    .map_err(|source| AnnounceProblem::Open { node, source })?;
                vacant.insert(opened)
            }
        };
        let clients = state
            .local_clients()
            .await
            .map_err(|source| AnnounceProblem::Table { node, source })?;
        Ok(clients.contains(&eud.eud_end().address()))
    }

    async fn announce(&mut self, eud: EudVeth) -> Result<Announced, PortError> {
        let end = eud.eud_end();
        let node = eud.node();
        let frame = announcement(end.address(), eud_address(node));
        let name = end.name();
        let entrance = Entrance::Named {
            dir: &self.dir,
            netns: Netns::Eud(node),
        };
        in_netns(entrance, move || {
            send(name.as_str(), &frame).map_err(|errno| PortError::Announce(node, errno.into()))
        })
        .await
    }
}

/// Sends `frame` whole out of the interface `name` of the current thread's namespace, on a packet
/// socket that receives nothing (protocol 0). The interface's link address comes from
/// `getifaddrs(3)`; a packet socket sends a whole frame out of the interface that address names.
fn send(name: &str, frame: &[u8]) -> Result<Announced, Errno> {
    let interface = nix::ifaddrs::getifaddrs()?
        .filter(|address| address.interface_name == name)
        .find_map(|address| address.address?.as_link_addr().copied())
        .ok_or(Errno::ENODEV)?;
    let socket = socket::socket(
        AddressFamily::Packet,
        SockType::Raw,
        SockFlag::SOCK_CLOEXEC,
        None,
    )?;
    match socket::sendto(socket.as_raw_fd(), frame, &interface, MsgFlags::empty()) {
        Ok(_) => Ok(Announced::Sent),
        // Down: the EUD is unplugged (`packet_snd`).
        Err(Errno::ENETDOWN) => Ok(Announced::Unplugged),
        Err(errno) => Err(errno),
    }
}

/// The run's announcer (ADR-132): the EUDs of the plan, announced from the namespaces under
/// `netns` while the run's recorders run.
#[derive(Debug)]
pub(crate) struct Announcer {
    euds: Vec<EudVeth>,
    netns: PathBuf,
}

impl Announcer {
    /// The announcer of `euds`, in the namespaces under `netns`.
    #[must_use]
    pub(crate) fn new(euds: Vec<EudVeth>, netns: &Path) -> Self {
        Self {
            euds,
            netns: netns.to_owned(),
        }
    }
}

/// The announcer's work, which never returns.
type Work = Pin<Box<dyn Future<Output = Infallible> + Send>>;

/// The announcer once started: its work runs while the run waits for its recorders to fail, which
/// it never does, and stops when they are stopped.
pub(crate) struct Announcing {
    work: Work,
}

impl std::fmt::Debug for Announcing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Announcing").finish_non_exhaustive()
    }
}

impl Recorder for Announcer {
    type Recording = Announcing;

    fn start(
        &mut self,
        start: Instant,
    ) -> impl Future<Output = Result<Announcing, PlayError>> + Send {
        let port = NetnsAnnouncements::new(&self.netns);
        let work: Work = Box::pin(announce(port, self.euds.clone(), start));
        future::ready(Ok(Announcing { work }))
    }
}

impl Recording for Announcing {
    async fn failed(&mut self) -> PlayError {
        // Cancel-safe: the work stays here between the waits.
        match (&mut self.work).await {}
    }

    fn stop(self) -> impl Future<Output = Result<(), PlayError>> + Send {
        // Nothing to wait for: the work goes with it.
        future::ready(Ok(()))
    }
}

#[cfg(test)]
mod tests;
