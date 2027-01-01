// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! batman-adv over generic netlink (07 §6.2, ADR-111): the best route to each originator and the
//! neighbours of a mesh interface, and its local clients (ADR-132), read-only. The numbers are those of batman-adv's
//! `include/uapi/linux/batman_adv.h`, asserted against the pinned release's by
//! `checks.header-numbers`. Skein runs `BATMAN_V` (04 §5): a throughput is batman's estimate,
//! which it keeps in multiples of 100 kbit/s and puts in its replies in kbit/s
//! (`batadv_v_neigh_dump_neigh`, `batadv_v_orig_dump_subentry`: `throughput * 100`). A reply is
//! checked once, here, and becomes typed values; a hard interface's name is a band's, as Skein
//! names its mesh interfaces (07, ADR-085). The simulator's metrics read it now; linkd (S4.07) and
//! radiod's batman-adv requests (S3.07) join it here.

use std::time::Duration;

use nix::errno::Errno;
use skein_common::error::HasKind;
use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Band, IfIndex, Throughput};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::genl::{
    Attribute, AttributeType, Command, Dump, Family, Message, Reader, ReplyError, sealed,
};

/// batman-adv's generic netlink family and its version (`batadv_netlink_family`).
const BATADV_FAMILY: &str = "batadv";
const BATADV_VERSION: u8 = 1;
/// `BATADV_CMD_GET_TRANSTABLE_LOCAL`.
const BATADV_CMD_GET_TRANSTABLE_LOCAL: Command<Batadv> =
    Command::new(6, "BATADV_CMD_GET_TRANSTABLE_LOCAL");
/// `BATADV_CMD_GET_ORIGINATORS`.
const BATADV_CMD_GET_ORIGINATORS: Command<Batadv> = Command::new(8, "BATADV_CMD_GET_ORIGINATORS");
/// `BATADV_CMD_GET_NEIGHBORS`.
const BATADV_CMD_GET_NEIGHBORS: Command<Batadv> = Command::new(9, "BATADV_CMD_GET_NEIGHBORS");
/// `BATADV_ATTR_MESH_IFINDEX` (u32): the mesh interface asked about.
const BATADV_ATTR_MESH_IFINDEX: AttributeType<Batadv> =
    AttributeType::new(3, "BATADV_ATTR_MESH_IFINDEX");
/// `BATADV_ATTR_HARD_IFNAME` (string): the interface an entry goes out of.
const BATADV_ATTR_HARD_IFNAME: AttributeType<Batadv> =
    AttributeType::new(7, "BATADV_ATTR_HARD_IFNAME");
/// `BATADV_ATTR_ORIG_ADDRESS` (6 bytes).
const BATADV_ATTR_ORIG_ADDRESS: AttributeType<Batadv> =
    AttributeType::new(9, "BATADV_ATTR_ORIG_ADDRESS");
/// `BATADV_ATTR_TT_ADDRESS` (6 bytes): a client's MAC.
const BATADV_ATTR_TT_ADDRESS: AttributeType<Batadv> =
    AttributeType::new(16, "BATADV_ATTR_TT_ADDRESS");
/// `BATADV_ATTR_FLAG_BEST` (flag): the route batman uses.
const BATADV_ATTR_FLAG_BEST: AttributeType<Batadv> =
    AttributeType::new(22, "BATADV_ATTR_FLAG_BEST");
/// `BATADV_ATTR_LAST_SEEN_MSECS` (u32).
const BATADV_ATTR_LAST_SEEN_MSECS: AttributeType<Batadv> =
    AttributeType::new(23, "BATADV_ATTR_LAST_SEEN_MSECS");
/// `BATADV_ATTR_NEIGH_ADDRESS` (6 bytes).
const BATADV_ATTR_NEIGH_ADDRESS: AttributeType<Batadv> =
    AttributeType::new(24, "BATADV_ATTR_NEIGH_ADDRESS");
/// `BATADV_ATTR_THROUGHPUT` (u32, kbit/s).
const BATADV_ATTR_THROUGHPUT: AttributeType<Batadv> =
    AttributeType::new(26, "BATADV_ATTR_THROUGHPUT");

/// `batadv`.
#[derive(Debug)]
pub struct Batadv;

impl Family for Batadv {
    const NAME: &'static str = BATADV_FAMILY;
    const VERSION: u8 = BATADV_VERSION;
}

/// The best route to an originator: through which neighbour, out of which band's interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    /// The originator: a node's primary address.
    pub originator: MacAddress,
    /// The neighbour it goes through.
    pub next_hop: MacAddress,
    /// The interface it goes out of.
    pub band: Band,
    /// batman's estimate of its throughput.
    pub throughput: Throughput,
    /// How long ago the originator was last heard through this neighbour.
    pub last_seen: Duration,
}

/// A neighbour batman hears (ELP), on one interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Neighbour {
    /// Its address on that band.
    pub address: MacAddress,
    /// The interface it is heard on.
    pub band: Band,
    /// batman's estimate of the throughput to it.
    pub throughput: Throughput,
    /// How long ago it was last heard.
    pub last_seen: Duration,
}

/// The dump `command` of the mesh interface at `mesh`.
fn request(command: Command<Batadv>, mesh: IfIndex) -> Message<Batadv> {
    Message::new(
        command,
        vec![Attribute::u32(BATADV_ATTR_MESH_IFINDEX, mesh.into())],
    )
}

/// `BATADV_CMD_GET_ORIGINATORS` of a mesh interface: its best route to each originator
/// (`best_routes`).
#[derive(Debug, Clone, Copy)]
pub struct Originators(IfIndex);

impl Originators {
    /// The originators of the mesh interface at `mesh`.
    #[must_use]
    pub const fn of(mesh: IfIndex) -> Self {
        Self(mesh)
    }
}

impl sealed::Sealed for Originators {
    fn read(replies: &[Message<Batadv>]) -> Result<Vec<Route>, BatmanError> {
        best_routes(replies)
    }
}

impl Dump for Originators {
    type Family = Batadv;
    type Read = Vec<Route>;
    type Error = BatmanError;

    fn request(&self) -> Message<Batadv> {
        request(BATADV_CMD_GET_ORIGINATORS, self.0)
    }
}

/// `BATADV_CMD_GET_NEIGHBORS` of a mesh interface: the neighbours it hears (`neighbours_of`).
#[derive(Debug, Clone, Copy)]
pub struct Neighbours(IfIndex);

impl Neighbours {
    /// The neighbours of the mesh interface at `mesh`.
    #[must_use]
    pub const fn of(mesh: IfIndex) -> Self {
        Self(mesh)
    }
}

impl sealed::Sealed for Neighbours {
    fn read(replies: &[Message<Batadv>]) -> Result<Vec<Neighbour>, BatmanError> {
        neighbours_of(replies)
    }
}

impl Dump for Neighbours {
    type Family = Batadv;
    type Read = Vec<Neighbour>;
    type Error = BatmanError;

    fn request(&self) -> Message<Batadv> {
        request(BATADV_CMD_GET_NEIGHBORS, self.0)
    }
}

/// `BATADV_CMD_GET_TRANSTABLE_LOCAL` of a mesh interface: its translation table's local clients,
/// those behind its own bridge (`local_clients`).
#[derive(Debug, Clone, Copy)]
pub struct LocalTranslations(IfIndex);

impl LocalTranslations {
    /// The local translations of the mesh interface at `mesh`.
    #[must_use]
    pub const fn of(mesh: IfIndex) -> Self {
        Self(mesh)
    }
}

impl sealed::Sealed for LocalTranslations {
    fn read(replies: &[Message<Batadv>]) -> Result<Vec<MacAddress>, BatmanError> {
        local_clients(replies)
    }
}

impl Dump for LocalTranslations {
    type Family = Batadv;
    type Read = Vec<MacAddress>;
    type Error = BatmanError;

    fn request(&self) -> Message<Batadv> {
        request(BATADV_CMD_GET_TRANSTABLE_LOCAL, self.0)
    }
}

/// The kernel's refusal of one of these dumps that says the mesh interface has no active primary
/// interface, not yet or no longer (`ENOENT`), as while its node boots or goes off: batman-adv ends
/// each dump with that error then (`batadv_primary_if_get_selected` in `batadv_orig_dump`,
/// `batadv_hardif_neigh_dump` and `batadv_tt_local_dump`, `net/batman-adv`).
pub const INACTIVE: Errno = Errno::ENOENT;

/// The clients of a local translations dump's `replies`, an entry each, in their order: an
/// address is there once per VLAN it is seen on.
///
/// # Errors
/// [`BatmanError::Reply`] for an entry that is not one, or lacks its client's address.
fn local_clients(replies: &[Message<Batadv>]) -> Result<Vec<MacAddress>, BatmanError> {
    replies
        .iter()
        .map(|reply| {
            let entry = Reader::of(reply, BATADV_CMD_GET_TRANSTABLE_LOCAL)?;
            Ok(entry.required(BATADV_ATTR_TT_ADDRESS, Reader::address)?)
        })
        .collect()
}

/// The best routes of an originators dump's `replies`, in their order; the other entries are left
/// out.
///
/// # Errors
/// [`BatmanError::Reply`] for an entry that is not one, or a best route that lacks something or
/// holds it in another form, and [`BatmanError::Interface`] for one out of a hard interface that
/// is not a band's.
fn best_routes(replies: &[Message<Batadv>]) -> Result<Vec<Route>, BatmanError> {
    let mut routes = Vec::new();
    for reply in replies {
        let entry = Reader::of(reply, BATADV_CMD_GET_ORIGINATORS)?;
        if !entry.has(BATADV_ATTR_FLAG_BEST) {
            continue;
        }
        routes.push(Route {
            originator: entry.required(BATADV_ATTR_ORIG_ADDRESS, Reader::address)?,
            next_hop: entry.required(BATADV_ATTR_NEIGH_ADDRESS, Reader::address)?,
            band: band(&entry)?,
            throughput: throughput(&entry)?,
            last_seen: last_seen(&entry)?,
        });
    }
    Ok(routes)
}

/// The neighbours of a neighbours dump's `replies`, in their order.
///
/// # Errors
/// [`BatmanError::Reply`] for an entry that is not one, or lacks something or holds it in another
/// form, and [`BatmanError::Interface`] for one heard on a hard interface that is not a band's.
fn neighbours_of(replies: &[Message<Batadv>]) -> Result<Vec<Neighbour>, BatmanError> {
    replies
        .iter()
        .map(|reply| {
            let entry = Reader::of(reply, BATADV_CMD_GET_NEIGHBORS)?;
            Ok(Neighbour {
                address: entry.required(BATADV_ATTR_NEIGH_ADDRESS, Reader::address)?,
                band: band(&entry)?,
                throughput: throughput(&entry)?,
                last_seen: last_seen(&entry)?,
            })
        })
        .collect()
}

/// Why a batman-adv reply is not what the request asked for.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(BatmanErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`BatmanError`]: its label in logs and metrics (ADR-216). A reply's is \
           one label, whatever the reply lacks ([`ReplyErrorKind`](crate::genl::ReplyErrorKind)), \
           as a count tells the dump that failed; the log's error chain says why."
)]
pub enum BatmanError {
    /// A reply that lacks something, or holds it in another form.
    #[error("batman-adv's reply")]
    #[strum_discriminants(strum(to_string = "batman-reply"))]
    Reply(#[from] ReplyError),
    /// A hard interface whose name is not a band's.
    #[error("a hard interface that is not a band's")]
    #[strum_discriminants(strum(to_string = "batman-interface-unknown"))]
    Interface(#[source] UnknownName),
}

impl TextForm for BatmanErrorKind {
    const WHAT: &'static str = "batman-adv error kind";
}

impl HasKind for BatmanError {
    type Kind = BatmanErrorKind;

    fn kind(&self) -> BatmanErrorKind {
        self.into()
    }
}

/// The band of an entry's hard interface, whose name is the band's.
fn band(entry: &Reader<'_, Batadv>) -> Result<Band, BatmanError> {
    let name = entry.required(BATADV_ATTR_HARD_IFNAME, Reader::text)?;
    name.parse().map_err(BatmanError::Interface)
}

fn last_seen(entry: &Reader<'_, Batadv>) -> Result<Duration, BatmanError> {
    let ms = entry.required(BATADV_ATTR_LAST_SEEN_MSECS, Reader::u32)?;
    Ok(Duration::from_millis(u64::from(ms)))
}

fn throughput(entry: &Reader<'_, Batadv>) -> Result<Throughput, BatmanError> {
    Ok(Throughput::from_kbps(
        entry.required(BATADV_ATTR_THROUGHPUT, Reader::u32)?,
    ))
}

#[cfg(test)]
mod tests;
