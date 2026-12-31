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
use std::pin::Pin;
use std::time::Duration;

use nix::errno::Errno;
use nix::sys::socket::{self, AddressFamily, MsgFlags, SockFlag, SockType};
use skein_common::identity::{MacAddress, NodeId};
use thiserror::Error;
use tokio::time::Instant;
use tracing::{debug, info};
use zerocopy::byteorder::network_endian::U16;
use zerocopy::{Immutable, IntoBytes, KnownLayout, Unaligned};

use super::clock::{since, ticks};
use super::events::PlayError;
use super::metrics::{NetnsState, NetnsStates, NodeStates as _, OpenError, ScrapeError};
use super::netns::in_netns;
use super::plan::{EudVeth, Netns, eud_address};
use super::ports::{EnterError, Entrances, NotHeld};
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

/// The EUDs announcing themselves (ADR-132): a gratuitous ARP reply from an EUD's end, in its
/// namespace, and what its node's batman-adv translation table says of it.
pub(crate) trait Announcements {
    /// What the translation table of `eud`'s node says of the EUD's MAC.
    fn table(
        &mut self,
        eud: EudVeth,
    ) -> impl Future<Output = Result<Table, AnnounceProblem>> + Send;

    /// Sends one announcement of `eud` from its end ([`EudVeth::eud_end`]), in its namespace.
    fn announce(
        &mut self,
        eud: EudVeth,
    ) -> impl Future<Output = Result<Announced, AnnounceError>> + Send;
}

/// Why an announcement could not be sent: the [`Announcements`] port's own error.
#[derive(Debug, Error)]
pub(crate) enum AnnounceError {
    /// The EUD's namespace is not the testbed's.
    #[error(transparent)]
    NotHeld(#[from] NotHeld),
    /// The EUD's namespace could not be entered, or the work there could not run.
    #[error(transparent)]
    Enter(#[from] EnterError),
    /// The packet socket could not be made, or the kernel refused the frame.
    #[error("node {0}'s EUD announcing itself")]
    Send(NodeId, #[source] Errno),
}

/// What an EUD's node's translation table says of the EUD's MAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Table {
    /// It holds it as a local client.
    Holds,
    /// It lacks it.
    Lacks,
    /// There is none: the node has no active mesh interface (off, or booting).
    NoMesh,
}

/// What came of an announcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Announced {
    /// It went out of the EUD's end.
    Sent,
    /// The EUD is unplugged: its end is down, and nothing went out.
    Unplugged,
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
    /// It announces itself, for the reason given.
    Announces(Why),
    /// It is quiet: it has been heard, and its node's TT still holds it.
    Heard,
}

/// Why an EUD announces itself in a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Its node's TT lacks it, or its node has none.
    Unknown,
    /// Its node's TT learnt it since its last announcement, so this one passes batman's wait.
    Learnt,
}

impl Turn {
    /// The turn of an EUD that is `heard`, of which its node's TT says `table`.
    const fn of(heard: Heard, table: Table) -> Self {
        match (heard, table) {
            (Heard::No | Heard::Yes, Table::Lacks | Table::NoMesh) => Self::Announces(Why::Unknown),
            (Heard::No, Table::Holds) => Self::Announces(Why::Learnt),
            (Heard::Yes, Table::Holds) => Self::Heard,
        }
    }
}

impl Why {
    /// Whether the EUD is heard after its announcement came to `sent`.
    const fn heard(self, sent: Announced) -> Heard {
        match (self, sent) {
            (Self::Learnt, Announced::Sent) => Heard::Yes,
            (Self::Unknown, Announced::Sent | Announced::Unplugged)
            | (Self::Learnt, Announced::Unplugged) => Heard::No,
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
    let mut ticks = ticks(start, PERIOD);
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
    let table = port.table(eud.link).await?;
    let heard = match Turn::of(eud.heard, table) {
        Turn::Announces(why) => {
            let sent = port
                .announce(eud.link)
                .await
                .map_err(|source| AnnounceProblem::Send { node, source })?;
            if sent == Announced::Sent {
                eud.sent = eud.sent.saturating_add(1);
            }
            debug!(%node, turn = ?why, ?table, ?sent, "EUD announcement");
            why.heard(sent)
        }
        Turn::Heard => Heard::Yes,
    };
    if heard == Heard::Yes && eud.heard == Heard::No {
        let t = since(start);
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
        source: OpenError,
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
        source: AnnounceError,
    },
}

impl Counted for AnnounceProblem {
    const LOGGED_AS: &'static str = "EUD announcements that failed in the last minute";

    fn kind(&self) -> &'static str {
        match self {
            Self::Open { .. } => "announce-open",
            Self::Table { .. } => "announce-table",
            Self::Send { .. } => "announce-send",
        }
    }
}

/// The announcements on simhost: the nodes' TTs over netlink from their namespaces (as the metrics
/// read them, ADR-111), each node's state opened when first needed; the announcements from packet
/// sockets made in the EUDs' namespaces, each entered through its entrance.
#[derive(Debug)]
pub(crate) struct NetnsAnnouncements {
    entrances: Entrances,
    states: NetnsStates,
    opened: BTreeMap<NodeId, NetnsState>,
}

impl NetnsAnnouncements {
    /// The announcements of the namespaces of `entrances`.
    #[must_use]
    pub(crate) fn new(entrances: &Entrances) -> Self {
        Self {
            entrances: entrances.clone(),
            states: NetnsStates::new(entrances),
            opened: BTreeMap::new(),
        }
    }
}

impl Announcements for NetnsAnnouncements {
    async fn table(&mut self, eud: EudVeth) -> Result<Table, AnnounceProblem> {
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
        Ok(match clients {
            Some(clients) if clients.contains(&eud.eud_end().address()) => Table::Holds,
            Some(_) => Table::Lacks,
            None => Table::NoMesh,
        })
    }

    async fn announce(&mut self, eud: EudVeth) -> Result<Announced, AnnounceError> {
        let end = eud.eud_end();
        let node = eud.node();
        let frame = announcement(end.address(), eud_address(node));
        let name = end.name();
        let entrance = self.entrances.get(Netns::Eud(node))?;
        in_netns(entrance, move |_| {
            send(name.as_str(), &frame).map_err(|errno| AnnounceError::Send(node, errno))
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

/// The run's announcer (ADR-132): the EUDs of the plan, announced from their namespaces while the
/// run's recorders run.
#[derive(Debug)]
pub(crate) struct Announcer {
    euds: Vec<EudVeth>,
}

impl Announcer {
    /// The announcer of `euds`.
    #[must_use]
    pub(crate) const fn new(euds: Vec<EudVeth>) -> Self {
        Self { euds }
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
        entrances: &Entrances,
    ) -> impl Future<Output = Result<Announcing, PlayError>> + Send {
        let port = NetnsAnnouncements::new(entrances);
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
