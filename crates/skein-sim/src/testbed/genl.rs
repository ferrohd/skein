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
use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::mem;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use futures::future::join_all;
use futures::{StreamExt as _, TryStreamExt as _};
use genetlink::GenetlinkHandle;
use netlink_packet_core::{
    DecodeError, DefaultNla, EmitWriter, Emitable, EncodeError, ErrorMessage, NLM_F_ACK,
    NLM_F_DUMP, NLM_F_REQUEST, NetlinkMessage, NetlinkPayload, Parseable, ParseableParametrized,
};
use netlink_packet_generic::{GenlFamily, GenlHeader, GenlMessage};
// netlink-sys, the socket layer genetlink shares with rtnetlink, which re-exports it.
use rtnetlink::sys::AsyncSocket as _;
use skein_common::identity::{MacAddress, NodeId, WIPHY_PERMANENT_ADDRESS, WIPHYS_DIR};
use skein_common::regulatory::Khz;
use skein_common::tx_power::TxLevel;
use tokio::task::{JoinError, JoinHandle};
use tokio_util::task::AbortOnDropHandle;
use tracing::Span;
use wl_nl80211::{
    Nl80211Attr, Nl80211BandAttr, Nl80211Frequency, Nl80211FrequencyAttr, Nl80211Handle,
    Nl80211Message,
};

pub(super) use self::reply::Reader;
pub(crate) use self::reply::ReplyError;
use super::lock;
use super::netns::{InNetns, Placed};
use super::plan::{Netns, Radio};
use super::ports::{FileAction, NetlinkSocket, PortError, RadioPower, Radios, run_connection};

mod reply;

/// hwsim's generic netlink family and its version (`hwsim_genl_family`).
const HWSIM_FAMILY: &str = "MAC80211_HWSIM";
const HWSIM_VERSION: u8 = 1;
/// `HWSIM_CMD_NEW_RADIO`.
const HWSIM_CMD_NEW_RADIO: u8 = 4;
/// `HWSIM_ATTR_CHANNELS` (u32).
const HWSIM_ATTR_CHANNELS: u16 = 9;
/// `HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE` (flag).
const HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE: u16 = 16;
/// `HWSIM_ATTR_RADIO_NAME` (string).
const HWSIM_ATTR_RADIO_NAME: u16 = 17;
/// `HWSIM_ATTR_NO_VIF` (flag).
const HWSIM_ATTR_NO_VIF: u16 = 18;
/// `HWSIM_ATTR_PERM_ADDR` (6 bytes).
const HWSIM_ATTR_PERM_ADDR: u16 = 22;

/// nl80211's generic netlink family and its version (`nl80211_fam`).
const NL80211_FAMILY: &str = "nl80211";
const NL80211_VERSION: u8 = 1;
/// `NL80211_CMD_SET_WIPHY_NETNS`.
const NL80211_CMD_SET_WIPHY_NETNS: u8 = 49;
/// `NL80211_ATTR_WIPHY` (u32).
const NL80211_ATTR_WIPHY: u16 = 1;
/// `NL80211_ATTR_NETNS_FD` (u32).
const NL80211_ATTR_NETNS_FD: u16 = 219;

/// Channels of each radio: one, so no channel contexts, which hwsim's radar simulation needs
/// (08 §2.2). Sent rather than left to the module's `channels` parameter.
const CHANNELS: u32 = 1;

/// The file of a wiphy's directory in [`WIPHYS_DIR`] that holds its index, which nl80211 names it
/// by: a decimal number and a newline (`SHOW_FMT(index, "%d", wiphy_idx)`, `net/wireless/sysfs.c`).
const WIPHY_INDEX: &str = "index";

/// A radio's wiphy index, which nl80211 names it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wiphy(u32);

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

/// mBm in a dBm (`NL80211_FREQUENCY_ATTR_MAX_TX_POWER` is in mBm).
const MBM_PER_DBM: u32 = 100;

/// What a wiphy dump's `messages` say the channel at `frequency` allows: its
/// `NL80211_FREQUENCY_ATTR_MAX_TX_POWER`, rounded down to whole dBm, since the card allows no
/// more. `None` when no message lists the channel with a power, or it is disabled. A split dump
/// spreads a band's channels over several messages, so every message is searched.
fn card_max<'m>(
    messages: impl IntoIterator<Item = &'m Nl80211Message>,
    frequency: Khz,
) -> Option<TxLevel> {
    // wl-nl80211's enums grow with the kernel's attributes: `if let` takes the one wanted.
    messages
        .into_iter()
        .flat_map(|message| &message.attributes)
        .filter_map(|attribute| {
            if let Nl80211Attr::WiphyBands(bands) = attribute {
                Some(bands)
            } else {
                None
            }
        })
        .flatten()
        .flat_map(|band| &band.attributes)
        .filter_map(|attribute| {
            if let Nl80211BandAttr::Freqs(channels) = attribute {
                Some(channels)
            } else {
                None
            }
        })
        .flatten()
        .find(|channel| centre(channel) == Some(frequency))
        .and_then(allowed)
}

/// A channel's centre: its MHz (`NL80211_FREQUENCY_ATTR_FREQ`) and its kHz offset (`_OFFSET`);
/// none without its MHz, or past `u32` kHz.
fn centre(channel: &Nl80211Frequency) -> Option<Khz> {
    let mut mhz = None;
    let mut offset = 0;
    for attribute in &channel.attributes {
        if let Nl80211FrequencyAttr::Freq(f) = attribute {
            mhz = Some(*f);
        } else if let Nl80211FrequencyAttr::Offset(khz) = attribute {
            offset = *khz;
        }
    }
    mhz.and_then(Khz::checked_from_mhz)
        .and_then(|grid| grid.as_khz().checked_add(offset))
        .map(Khz::from_khz)
}

/// What a channel allows: none if it is disabled, else its power in whole dBm.
fn allowed(channel: &Nl80211Frequency) -> Option<TxLevel> {
    let disabled = channel
        .attributes
        .iter()
        .any(|attribute| matches!(attribute, Nl80211FrequencyAttr::Disabled));
    let mbm = channel.attributes.iter().find_map(|attribute| {
        if let Nl80211FrequencyAttr::MaxTxPower(mbm) = attribute {
            Some(*mbm)
        } else {
            None
        }
    })?;
    (!disabled).then(|| TxLevel::from_dbm(u8::try_from(mbm / MBM_PER_DBM).unwrap_or(u8::MAX)))
}

/// A generic netlink family skein-sim sends requests to.
pub(super) trait Family: fmt::Debug {
    /// Its name, which the kernel resolves to an ID.
    const NAME: &'static str;
    /// The version its requests carry.
    const VERSION: u8;
}

/// `MAC80211_HWSIM`.
#[derive(Debug)]
pub(super) struct Hwsim;

impl Family for Hwsim {
    const NAME: &'static str = HWSIM_FAMILY;
    const VERSION: u8 = HWSIM_VERSION;
}

/// `nl80211`.
#[derive(Debug)]
pub(super) struct Nl80211;

impl Family for Nl80211 {
    const NAME: &'static str = NL80211_FAMILY;
    const VERSION: u8 = NL80211_VERSION;
}

/// A request to a family, or its reply. Its attributes are netlink-packet-core's: a request's
/// built with [`u32_attr`], [`text_attr`] and the like, a reply's kept as they came.
#[derive(Debug)]
pub(super) struct Message<F> {
    command: u8,
    attributes: Vec<DefaultNla>,
    family: PhantomData<F>,
}

impl<F> Message<F> {
    pub(super) const fn new(command: u8, attributes: Vec<DefaultNla>) -> Self {
        Self {
            command,
            attributes,
            family: PhantomData,
        }
    }

    /// Its command.
    pub(super) const fn command(&self) -> u8 {
        self.command
    }

    /// Its attributes, in order.
    pub(super) fn attributes(&self) -> &[DefaultNla] {
        &self.attributes
    }
}

/// Sends `request` as a dump over `handle` and collects every reply. A refusal is the kernel's
/// errno ([`PortError::Refused`]), whether it refused the dump or ended it with an error.
pub(super) async fn dump<F: Family>(
    handle: &GenetlinkHandle,
    request: Message<F>,
) -> Result<Vec<Message<F>>, PortError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(request));
    message.header.flags = NLM_F_REQUEST | NLM_F_DUMP;
    let mut replies = handle
        .request(message)
        .await
        .map_err(PortError::Genetlink)?;
    let mut messages = Vec::new();
    while let Some(reply) = replies.next().await {
        let payload = reply.map_err(PortError::Genetlink)?.payload;
        messages.extend(dumped(payload)?);
    }
    Ok(messages)
}

/// What one message of a dump's answer is: a reply, the kernel's refusal (its errno), or nothing.
/// netlink-proto ends the answer at the dump's end, and hands on an end only if it carries an
/// error, so a dump the kernel cut short does not pass for a whole one. Anything else, an
/// acknowledgement or a payload netlink-packet-core adds as the protocol grows, is no reply.
fn dumped<F>(
    payload: NetlinkPayload<GenlMessage<Message<F>>>,
) -> Result<Option<Message<F>>, PortError> {
    if let NetlinkPayload::InnerMessage(genl) = payload {
        Ok(Some(genl.payload))
    } else if let NetlinkPayload::Error(error) = &payload
        && !error.is_ack()
    {
        Err(PortError::Refused(error.to_io()))
    } else if let NetlinkPayload::Done(done) = &payload
        && let Some(code) = done.code
        && code != 0
    {
        Err(PortError::Refused(io::Error::from_raw_os_error(
            code.saturating_abs(),
        )))
    } else {
        Ok(None)
    }
}

/// `HWSIM_CMD_NEW_RADIO` for `radio`: its name and permanent address, one channel, no default
/// interface (the node creates its own, as `skein-radiod` does), destroyed with the socket.
fn new_radio(radio: Radio) -> Message<Hwsim> {
    Message::new(
        HWSIM_CMD_NEW_RADIO,
        vec![
            text_attr(HWSIM_ATTR_RADIO_NAME, &radio.to_string()),
            DefaultNla::new(HWSIM_ATTR_PERM_ADDR, radio.address().octets().to_vec()),
            u32_attr(HWSIM_ATTR_CHANNELS, CHANNELS),
            flag(HWSIM_ATTR_NO_VIF),
            flag(HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE),
        ],
    )
}

/// `NL80211_CMD_SET_WIPHY_NETNS`: moves `wiphy` into the namespace open as `netns_fd`.
fn set_wiphy_netns(wiphy: Wiphy, netns_fd: u32) -> Message<Nl80211> {
    Message::new(
        NL80211_CMD_SET_WIPHY_NETNS,
        vec![
            u32_attr(NL80211_ATTR_WIPHY, wiphy.0),
            u32_attr(NL80211_ATTR_NETNS_FD, netns_fd),
        ],
    )
}

/// The attribute `kind` holding a 32-bit number, in host order, as `nla_put_u32` puts it.
pub(super) fn u32_attr(kind: u16, value: u32) -> DefaultNla {
    DefaultNla::new(kind, value.to_ne_bytes().to_vec())
}

/// The attribute `kind` holding `text` and its terminating NUL, as `nla_put_string` puts it.
pub(super) fn text_attr(kind: u16, text: &str) -> DefaultNla {
    DefaultNla::new(kind, [text.as_bytes(), &[0]].concat())
}

/// The flag `kind`, set: present, without a value (`nla_put_flag`).
fn flag(kind: u16) -> DefaultNla {
    DefaultNla::new(kind, Vec::new())
}

impl<F: Family> GenlFamily for Message<F> {
    fn family_name() -> &'static str {
        F::NAME
    }

    fn command(&self) -> u8 {
        self.command
    }

    fn outbound_version() -> u8 {
        F::VERSION
    }
}

impl<F> Emitable for Message<F> {
    fn emit_value(&self, out: &mut EmitWriter<'_>) -> Result<(), EncodeError> {
        self.attributes.as_slice().emit_nested(out)
    }
}

/// A reply as the kernel sent it, written in hex: its generic netlink header (command, version, two
/// reserved bytes), then its attributes. For the tests that replay recorded replies.
#[cfg(test)]
pub(super) fn recorded<F>(reply: &str) -> Message<F> {
    let bytes = recorded_bytes(reply);
    let header = GenlHeader {
        cmd: bytes[0],
        version: bytes[1],
    };
    Message::parse_with_param(&bytes[4..], header).expect("a reply")
}

/// The bytes of `text`, hex digits with whitespace anywhere between them: a reply as [`recorded`]
/// takes it, or bytes as a standard prints them.
#[cfg(test)]
pub(super) fn recorded_bytes(text: &str) -> Vec<u8> {
    let digits: String = text.split_whitespace().collect();
    hex::decode(digits).expect("hex")
}

/// The reply to `command` whose attributes are `bytes`, what follows its generic netlink header;
/// `None` if they are no attributes.
#[cfg(test)]
pub(super) fn reply_of<F>(command: u8, bytes: &[u8]) -> Option<Message<F>> {
    let header = GenlHeader {
        cmd: command,
        version: 1,
    };
    Message::parse_with_param(bytes, header).ok()
}

/// `bytes` with a few of them changed, and maybe cut: a reply almost as the kernel sent it.
#[cfg(test)]
pub(super) fn changed(bytes: Vec<u8>) -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
    use proptest::prelude::*;
    let length = bytes.len();
    (
        prop::collection::vec((0..length, any::<u8>()), 1..8),
        prop::option::of(0..length),
    )
        .prop_map(move |(changes, cut)| {
            let mut changed = bytes.clone();
            for (at, byte) in changes {
                changed[at] = byte;
            }
            changed.truncate(cut.unwrap_or(length));
            changed
        })
}

impl<F> ParseableParametrized<[u8], GenlHeader> for Message<F> {
    fn parse_with_param(buffer: &[u8], header: GenlHeader) -> Result<Self, DecodeError> {
        Ok(Self::new(header.cmd, attributes_of(buffer)?))
    }
}

/// The attributes `bytes` hold, in order: a reply's, after its generic netlink header, or those
/// nested in an attribute's value.
fn attributes_of(bytes: &[u8]) -> Result<Vec<DefaultNla>, DecodeError> {
    Vec::parse(bytes)
}

/// The radios port over generic netlink: a socket for hwsim and nl80211 per node, opened with its
/// node's first radio. A node's radios live as long as its socket does. The sockets are behind a
/// lock held for no request, so one node's radios are made or destroyed while another's are.
#[derive(Debug, Default)]
pub(crate) struct Genl {
    sockets: Mutex<BTreeMap<NodeId, Socket>>,
    /// The releases whose close was dropped before they ended ([`Release`]), which
    /// [`Genl::destroy_all`] waits for.
    cut: Mutex<Vec<JoinHandle<()>>>,
}

/// A generic netlink socket: the handle requests go through, the task running its connection,
/// which owns the socket and is aborted when this is dropped, and the socket's last descriptor.
///
/// Dropped without [`Socket::close`], the socket is released on the runtime's thread, where this or
/// the connection's task is dropped: only a testbed dropped without its removal, or a panic, does
/// that, and never during the play, which borrows the testbed.
#[derive(Debug)]
struct Socket {
    handle: GenetlinkHandle,
    connection: AbortOnDropHandle<()>,
    /// A duplicate of the connection's descriptor, closed after it: the socket's release happens in
    /// this one's close(2), which [`Socket::close`] does on a blocking thread.
    last: OwnedFd,
}

impl Genl {
    /// The sockets, locked ([`lock()`]): a socket is put in or taken out in one step.
    fn sockets(&self) -> MutexGuard<'_, BTreeMap<NodeId, Socket>> {
        lock(&self.sockets)
    }

    /// A handle to the socket of `node`'s radios, opened if it is not; its clones share the
    /// socket.
    fn socket(&self, node: NodeId) -> Result<GenetlinkHandle, PortError> {
        let mut sockets = self.sockets();
        let socket = match sockets.entry(node) {
            Entry::Occupied(socket) => socket.into_mut(),
            Entry::Vacant(free) => free.insert(Socket::open()?),
        };
        Ok(socket.handle.clone())
    }
}

impl Socket {
    /// Opens a socket.
    fn open() -> Result<Self, PortError> {
        let (mut connection, handle, _) =
            genetlink::new_connection().map_err(PortError::GenericSocket)?;
        // Every request gets its acknowledgement: the first radio's ID is 0, so `NEW_RADIO`'s ack
        // is a plain one, which netlink-proto would otherwise drop (measured in the VM test
        // `sim-testbed`, 2026-12-20).
        connection.set_forward_ack(true);
        let last = connection
            .socket_mut()
            .socket_ref()
            .as_fd()
            .try_clone_to_owned()
            .map_err(|e| PortError::Socket(NetlinkSocket::Generic, e))?;
        Ok(Self {
            handle,
            connection: AbortOnDropHandle::new(tokio::spawn(run_connection(
                NetlinkSocket::Generic,
                connection,
            ))),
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
    async fn close(self, cut: &Mutex<Vec<JoinHandle<()>>>) -> Result<(), PortError> {
        let Self {
            handle,
            connection,
            last,
        } = self;
        drop(handle);
        // The connection's descriptor closes with the connection, which owns it. A drop would only
        // schedule the abort; the await returns once the connection is gone (ADR-157), so that
        // `last` is the socket's last descriptor.
        connection.abort();
        let ended = connection.await;
        let released = Release::spawn(last, cut).ended().await;
        closed(ended)?;
        released.map_err(PortError::Task)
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

/// Sends `request` over `handle` and waits for the kernel's acknowledgement: [`acknowledgement`].
async fn acknowledged<F: Family>(
    handle: GenetlinkHandle,
    request: Message<F>,
) -> Result<u32, PortError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(request));
    message.header.flags = NLM_F_REQUEST | NLM_F_ACK;
    let mut replies = handle
        .request(message)
        .await
        .map_err(PortError::Genetlink)?;
    while let Some(reply) = replies.next().await {
        let reply = reply.map_err(PortError::Genetlink)?;
        if let NetlinkPayload::Error(error) = reply.payload {
            return acknowledgement(&error);
        }
    }
    Err(PortError::NoReply)
}

/// What an acknowledgement says: 0, or what a command returns on success (hwsim's `NEW_RADIO`
/// returns the radio's ID); or, for a negative code, the errno of the kernel's refusal.
#[expect(
    clippy::map_err_ignore,
    reason = "a negative code is the errno, which `to_io` keeps"
)]
fn acknowledgement(error: &ErrorMessage) -> Result<u32, PortError> {
    u32::try_from(error.code).map_err(|_| PortError::Refused(error.to_io()))
}

impl Radios for Genl {
    type Created = NewRadio;

    async fn create(&self, radio: Radio) -> Result<NewRadio, PortError> {
        acknowledged(self.socket(radio.node())?, new_radio(radio)).await?;
        // The kernel names a radio whose name is taken `phy<N>` without an error, so the radio of
        // this name must be the one just made: it has this radio's address. It is still in
        // skein-sim's namespace, whose wiphys skein-sim's sysfs lists.
        let dir = Path::new(WIPHYS_DIR).join(radio.to_string());
        let address = match read(&dir.join(WIPHY_PERMANENT_ADDRESS)).await {
            Ok(address) => address,
            Err(PortError::File { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Err(PortError::NameTaken(radio));
            }
            Err(e) => return Err(e),
        };
        if address.parse::<MacAddress>().ok() != Some(radio.address()) {
            return Err(PortError::NameTaken(radio));
        }
        let path = dir.join(WIPHY_INDEX);
        let text = read(&path).await?;
        match text.parse() {
            Ok(index) => Ok(NewRadio {
                radio,
                wiphy: Wiphy(index),
            }),
            Err(source) => Err(PortError::WiphyIndex { path, text, source }),
        }
    }

    async fn card_max(&self, radio: &NewRadio, frequency: Khz) -> Result<TxLevel, PortError> {
        let nl80211 = Nl80211Handle::from(self.socket(radio.radio.node())?);
        let replies: Vec<_> = nl80211
            .wiphy()
            .get()
            .wiphy_index(radio.wiphy.0)
            .execute()
            .await
            .try_collect()
            .await
            .map_err(|e| PortError::Nl80211(Box::new(e)))?;
        card_max(replies.iter().map(|reply| &reply.payload), frequency).ok_or(
            PortError::NoCardMax {
                radio: radio.radio,
                frequency,
            },
        )
    }

    async fn move_to(&self, radio: Placed<'_, NewRadio>) -> Result<(), PortError> {
        let (radio, into) = radio.into_parts();
        let handle = self.socket(radio.radio.node())?;
        acknowledged(handle, set_wiphy_netns(radio.wiphy, into.number())).await?;
        Ok(())
    }

    async fn destroy_all(self) -> Result<(), PortError> {
        let Self { sockets, cut } = self;
        let sockets = mem::take(&mut *lock(&sockets));
        // Every socket is closed, all at once, as their releases' waits in the kernel overlap
        // (ADR-158), even after one fails; then every release a dropped close left is waited for.
        // The first failure, in node order, is reported.
        let closes = sockets.into_values().map(|socket| socket.close(&cut));
        let mut failed: Result<(), PortError> = join_all(closes).await.into_iter().collect();
        // Taken out first: no lock is held over a wait.
        let left = mem::take(&mut *lock(&cut));
        for release in left {
            let released = release.await.map_err(PortError::Task);
            if failed.is_ok() {
                failed = released;
            }
        }
        failed
    }
}

impl RadioPower for Genl {
    async fn destroy(&self, node: NodeId) -> Result<(), PortError> {
        // Taken out before the wait, so the lock is not held for it.
        let socket = self.sockets().remove(&node);
        match socket {
            Some(socket) => socket.close(&self.cut).await,
            None => Ok(()),
        }
    }
}

/// How the connection's task ended once aborted: cancelled as asked, or with a panic, which is the
/// task's failure.
fn closed(ended: Result<(), JoinError>) -> Result<(), PortError> {
    match ended {
        Ok(()) => Ok(()),
        Err(e) if e.is_cancelled() => Ok(()),
        Err(e) => Err(PortError::Task(e)),
    }
}

/// A kernel file's content, without the trailing newline.
async fn read(path: &Path) -> Result<String, PortError> {
    tokio::fs::read_to_string(path)
        .await
        .map(|text| text.trim_end().to_owned())
        .map_err(|e| PortError::file(FileAction::Read, path, e))
}

#[cfg(test)]
mod tests;
