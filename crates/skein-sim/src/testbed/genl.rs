// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! hwsim radios over generic netlink (ADR-090, ADR-093): created with `HWSIM_CMD_NEW_RADIO`, moved
//! with nl80211's `NL80211_CMD_SET_WIPHY_NETNS`. Numbers are those of the kernel's
//! `drivers/net/wireless/virtual/mac80211_hwsim.h` and `include/uapi/linux/nl80211.h` (7.3.9,
//! checked by compiling against them).
//!
//! Every radio is created to be destroyed when the socket that created it closes
//! (`HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE`): [`Genl::destroy_all`] closes it, and so does the kernel if
//! skein-sim dies, so a run leaves no radios behind.

use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};

use futures::StreamExt as _;
use genetlink::GenetlinkHandle;
use netlink_packet_core::{
    DecodeError, DefaultNla, Emitable, NLM_F_ACK, NLM_F_REQUEST, NetlinkMessage, NetlinkPayload,
    Nla, NlaBuffer, NlasIterator, Parseable, ParseableParametrized,
};
use netlink_packet_generic::{GenlFamily, GenlHeader, GenlMessage};
use skein_common::identity::MacAddress;
use tokio::fs::File;
use tokio::task::{JoinError, JoinHandle};

use super::netns;
use super::plan::{Netns, Radio};
use super::ports::{PortError, Radios, Wiphy};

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

/// Where the kernel lists the wiphys of skein-sim's namespace, by name.
const SYSFS_WIPHYS: &str = "/sys/class/ieee80211";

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

/// A request to a family, or its reply.
#[derive(Debug)]
pub(super) struct Message<F> {
    command: u8,
    attributes: Vec<Attribute>,
    family: PhantomData<F>,
}

impl<F> Message<F> {
    const fn new(command: u8, attributes: Vec<Attribute>) -> Self {
        Self {
            command,
            attributes,
            family: PhantomData,
        }
    }
}

/// `HWSIM_CMD_NEW_RADIO` for `radio`: its name and permanent address, one channel, no default
/// interface (the node creates its own, as `skein-radiod` does), destroyed with the socket.
pub(super) fn new_radio(radio: Radio) -> Message<Hwsim> {
    Message::new(
        HWSIM_CMD_NEW_RADIO,
        vec![
            Attribute::Text(HWSIM_ATTR_RADIO_NAME, radio.to_string()),
            Attribute::Bytes(HWSIM_ATTR_PERM_ADDR, radio.address().octets().to_vec()),
            Attribute::U32(HWSIM_ATTR_CHANNELS, CHANNELS),
            Attribute::Flag(HWSIM_ATTR_NO_VIF),
            Attribute::Flag(HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE),
        ],
    )
}

/// `NL80211_CMD_SET_WIPHY_NETNS`: moves `wiphy` into the namespace open as `netns_fd`.
pub(super) fn set_wiphy_netns(wiphy: Wiphy, netns_fd: u32) -> Message<Nl80211> {
    Message::new(
        NL80211_CMD_SET_WIPHY_NETNS,
        vec![
            Attribute::U32(NL80211_ATTR_WIPHY, wiphy.0),
            Attribute::U32(NL80211_ATTR_NETNS_FD, netns_fd),
        ],
    )
}

/// A netlink attribute of the kinds skein-sim sends; a reply's are kept as they came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Attribute {
    /// A 32-bit number, in host order.
    U32(u16, u32),
    /// A flag: present means set.
    Flag(u16),
    /// Bytes.
    Bytes(u16, Vec<u8>),
    /// A string, sent with its terminating NUL as `nla_put_string` does.
    Text(u16, String),
    /// An attribute of a reply.
    Other(DefaultNla),
}

impl Nla for Attribute {
    fn value_len(&self) -> usize {
        match self {
            Self::U32(..) => size_of::<u32>(),
            Self::Flag(_) => 0,
            Self::Bytes(_, bytes) => bytes.len(),
            // The terminating NUL.
            Self::Text(_, text) => text.len().saturating_add(1),
            Self::Other(nla) => nla.value_len(),
        }
    }

    fn kind(&self) -> u16 {
        match self {
            Self::U32(kind, _) | Self::Flag(kind) | Self::Bytes(kind, _) | Self::Text(kind, _) => {
                *kind
            }
            Self::Other(nla) => nla.kind(),
        }
    }

    fn emit_value(&self, buffer: &mut [u8]) {
        match self {
            Self::U32(_, value) => buffer[..size_of::<u32>()].copy_from_slice(&value.to_ne_bytes()),
            Self::Flag(_) => {}
            Self::Bytes(_, bytes) => buffer[..bytes.len()].copy_from_slice(bytes),
            Self::Text(_, text) => {
                buffer[..text.len()].copy_from_slice(text.as_bytes());
                buffer[text.len()] = 0;
            }
            Self::Other(nla) => nla.emit_value(buffer),
        }
    }
}

impl<F: Family> GenlFamily for Message<F> {
    fn family_name() -> &'static str {
        F::NAME
    }

    fn command(&self) -> u8 {
        self.command
    }

    fn version(&self) -> u8 {
        F::VERSION
    }
}

impl<F> Emitable for Message<F> {
    fn buffer_len(&self) -> usize {
        self.attributes.as_slice().buffer_len()
    }

    fn emit(&self, buffer: &mut [u8]) {
        self.attributes.as_slice().emit(buffer);
    }
}

impl<F> ParseableParametrized<[u8], GenlHeader> for Message<F> {
    fn parse_with_param(buffer: &[u8], header: GenlHeader) -> Result<Self, DecodeError> {
        let attributes = NlasIterator::new(buffer)
            .map(|nla| {
                nla.and_then(|nla: NlaBuffer<&[u8]>| DefaultNla::parse(&nla))
                    .map(Attribute::Other)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self::new(header.cmd, attributes))
    }
}

/// The radios port over generic netlink: one socket for hwsim and nl80211. The radios live as long
/// as it does.
#[derive(Debug)]
pub struct Genl {
    handle: GenetlinkHandle,
    connection: JoinHandle<()>,
    netns_dir: PathBuf,
}

impl Genl {
    /// Opens the socket; the namespaces radios move into are in `netns_dir`.
    ///
    /// # Errors
    /// [`PortError::Io`] if the socket cannot be opened.
    pub fn connect(netns_dir: &Path) -> Result<Self, PortError> {
        let (mut connection, handle, _) = genetlink::new_connection()
            .map_err(|e| PortError::io("opening a generic netlink socket", e))?;
        // Every request gets its acknowledgement: the first radio's ID is 0, so `NEW_RADIO`'s ack
        // is a plain one, which netlink-proto would otherwise drop (measured in the VM test
        // `sim-testbed`, 2026-12-20).
        connection.set_forward_ack(true);
        Ok(Self {
            handle,
            connection: tokio::spawn(connection),
            netns_dir: netns_dir.to_owned(),
        })
    }

    /// Sends `request` and waits for the kernel's acknowledgement, whose code is returned: 0, or
    /// what a command returns on success (hwsim's `NEW_RADIO` returns the radio's ID).
    #[expect(
        clippy::map_err_ignore,
        reason = "a negative code is the errno, which `to_io` keeps"
    )]
    async fn acknowledged<F: Family>(&mut self, request: Message<F>) -> Result<u32, PortError> {
        let mut message = NetlinkMessage::from(GenlMessage::from_payload(request));
        message.header.flags = NLM_F_REQUEST | NLM_F_ACK;
        let mut replies = self
            .handle
            .request(message)
            .await
            .map_err(|e| PortError::Netlink(Box::new(e)))?;
        while let Some(reply) = replies.next().await {
            let reply = reply.map_err(|e| PortError::Netlink(Box::new(e)))?;
            if let NetlinkPayload::Error(error) = reply.payload {
                return match error.code {
                    None => Ok(0),
                    Some(code) => {
                        u32::try_from(code.get()).map_err(|_| PortError::Refused(error.to_io()))
                    }
                };
            }
        }
        Err(PortError::NoReply)
    }
}

impl Radios for Genl {
    async fn create(&mut self, radio: Radio) -> Result<Wiphy, PortError> {
        self.acknowledged(new_radio(radio)).await?;
        // The kernel names a radio whose name is taken `phy<N>` without an error, so the radio of
        // this name must be the one just made: it has this radio's address.
        let dir = Path::new(SYSFS_WIPHYS).join(radio.to_string());
        let address = match read(&dir.join("macaddress")).await {
            Ok(address) => address,
            Err(PortError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Err(PortError::NameTaken(radio));
            }
            Err(e) => return Err(e),
        };
        if address.parse::<MacAddress>().ok() != Some(radio.address()) {
            return Err(PortError::NameTaken(radio));
        }
        let path = dir.join("index");
        let index = read(&path).await?;
        let index = index.parse().map_err(|e| {
            PortError::io(
                format!("reading {} ({index:?})", path.display()),
                io::Error::new(io::ErrorKind::InvalidData, e),
            )
        })?;
        Ok(Wiphy(index))
    }

    async fn move_to(&mut self, radio: Radio, wiphy: Wiphy, netns: Netns) -> Result<(), PortError> {
        let path = netns::path(&self.netns_dir, netns);
        let file = File::open(&path)
            .await
            .map_err(|e| PortError::io(format!("opening {}", path.display()), e))?;
        let fd = u32::try_from(file.as_raw_fd()).map_err(|e| {
            PortError::io(
                format!("moving {radio}: the namespace's file descriptor is negative"),
                io::Error::other(e),
            )
        })?;
        self.acknowledged(set_wiphy_netns(wiphy, fd)).await?;
        drop(file);
        Ok(())
    }

    async fn destroy_all(self) -> Result<(), PortError> {
        let Self {
            handle, connection, ..
        } = self;
        drop(handle);
        // The socket closes with the connection; hwsim then destroys every radio made through it.
        connection.abort();
        closed(connection.await)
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
        .map_err(|e| PortError::io(format!("reading {}", path.display()), e))
}

#[cfg(test)]
mod tests;
