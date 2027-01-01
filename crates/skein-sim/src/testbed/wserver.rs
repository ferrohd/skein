// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's wserver protocol (08 §2.3, ADR-105): the two requests skein-sim sends, Skein's
//! patches to the fork, each on one direction of a link: `ONE_WAY_SNR_UPDATE` sets its SNR (patch
//! 0001, ADR-087), `ONE_WAY_GRAY_UPDATE` whether it loses its unicast data frames (patch 0011,
//! ADR-204).
//!
//! The wire format is the fork's `wmediumd/wserver_messages.h` at the pinned commit with Skein's
//! patches (`nix/pkgs/wmediumd`): packed structs in network byte order. Its numbers are each a
//! constant whose doc comment starts with its C name, or, for the messages' sizes and their fields'
//! offsets, with its `sizeof` or `offsetof`, asserted against that header by
//! `checks.header-numbers`. A request starts with its type; its reply has the type + 1, echoes the
//! request and ends with a result. The run is in SNR mode, where the fork answers `ERRPROB_UPDATE`
//! and `POSITION_UPDATE` with "wrong mode", so they are not sent.
//!
//! The request and the reply are written and read as ADR-138 does the network's headers:
//! `#[repr(C)]` structs of bytes and network-order fields that zerocopy casts to and from bytes,
//! each laid out as those sizes and offsets when the crate compiles.

use std::io;
use std::mem::{offset_of, size_of};
use std::path::{Path, PathBuf};

use skein_common::identity::MacAddress;
use skein_sim_model::link::{Snr, UnicastData};
use thiserror::Error;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;
use zerocopy::byteorder::network_endian::I32;
use zerocopy::{FromBytes, Immutable, IntoBytes, transmute, transmute_ref};

use super::wire::ETH_ALEN;

/// `WSERVER_ONE_WAY_SNR_UPDATE_REQUEST_TYPE` (patch 0001).
const ONE_WAY_SNR_UPDATE_REQUEST: u8 = 25;
/// `WSERVER_ONE_WAY_SNR_UPDATE_RESPONSE_TYPE`.
const ONE_WAY_SNR_UPDATE_RESPONSE: u8 = 26;
/// `sizeof(one_way_snr_update_request)`: a request (its type, the two stations' addresses, the SNR
/// as a 32-bit integer).
const REQUEST_LEN: usize = 1 + 6 + 6 + 4;
/// `offsetof(one_way_snr_update_request, from_addr)`: the transmitting station's address.
const REQUEST_FROM: usize = 1;
/// `offsetof(one_way_snr_update_request, to_addr)`: the receiving station's address.
const REQUEST_TO: usize = 7;
/// `offsetof(one_way_snr_update_request, snr)`: the SNR.
const REQUEST_SNR: usize = 13;
/// `sizeof(one_way_snr_update_response)`: a reply (its type, the request, the result).
const REPLY_LEN: usize = 1 + REQUEST_LEN + 1;
/// `offsetof(one_way_snr_update_response, request)`: the request it answers.
const REPLY_REQUEST: usize = 1;
/// `offsetof(one_way_snr_update_response, update_result)`: the result.
const REPLY_RESULT: usize = 18;

/// `WSERVER_ONE_WAY_GRAY_UPDATE_REQUEST_TYPE` (patch 0011).
const ONE_WAY_GRAY_UPDATE_REQUEST: u8 = 27;
/// `WSERVER_ONE_WAY_GRAY_UPDATE_RESPONSE_TYPE`.
const ONE_WAY_GRAY_UPDATE_RESPONSE: u8 = 28;
/// `sizeof(one_way_gray_update_request)`: a request (its type, the two stations' addresses, a byte:
/// gray or not).
const GRAY_REQUEST_LEN: usize = 1 + 6 + 6 + 1;
/// `offsetof(one_way_gray_update_request, from_addr)`: the transmitting station's address.
const GRAY_REQUEST_FROM: usize = 1;
/// `offsetof(one_way_gray_update_request, to_addr)`: the receiving station's address.
const GRAY_REQUEST_TO: usize = 7;
/// `offsetof(one_way_gray_update_request, gray)`: 1 gray, 0 not.
const GRAY_REQUEST_GRAY: usize = 13;
/// `sizeof(one_way_gray_update_response)`: a reply (its type, the request, the result).
const GRAY_REPLY_LEN: usize = 1 + GRAY_REQUEST_LEN + 1;
/// `offsetof(one_way_gray_update_response, request)`: the request it answers.
const GRAY_REPLY_REQUEST: usize = 1;
/// `offsetof(one_way_gray_update_response, update_result)`: the result.
const GRAY_REPLY_RESULT: usize = 15;

/// `WUPDATE_SUCCESS`.
const SUCCESS: u8 = 0;
/// `WUPDATE_INTF_NOTFOUND`.
const STATION_NOT_FOUND: u8 = 1;
/// `WUPDATE_WRONG_MODE`.
const WRONG_MODE: u8 = 3;

/// A request (`one_way_snr_update_request`).
#[derive(Debug, Clone, Copy, FromBytes, IntoBytes, Immutable)]
#[repr(C)]
struct Request {
    kind: u8,
    from: [u8; ETH_ALEN],
    to: [u8; ETH_ALEN],
    snr: I32,
}

/// A reply (`one_way_snr_update_response`).
#[derive(Debug, Clone, Copy, FromBytes, Immutable)]
#[repr(C)]
struct Reply {
    kind: u8,
    request: Request,
    result: u8,
}

/// A gray request (`one_way_gray_update_request`).
#[derive(Debug, Clone, Copy, FromBytes, IntoBytes, Immutable)]
#[repr(C)]
struct GrayRequest {
    kind: u8,
    from: [u8; ETH_ALEN],
    to: [u8; ETH_ALEN],
    gray: u8,
}

/// A gray reply (`one_way_gray_update_response`).
#[derive(Debug, Clone, Copy, FromBytes, Immutable)]
#[repr(C)]
struct GrayReply {
    kind: u8,
    request: GrayRequest,
    result: u8,
}

// Each struct is laid out as the fork's: its size and offsets are the constants that
// `checks.header-numbers` asserts against `wserver_messages.h`.
const _: () = {
    assert!(size_of::<Request>() == REQUEST_LEN);
    assert!(offset_of!(Request, from) == REQUEST_FROM);
    assert!(offset_of!(Request, to) == REQUEST_TO);
    assert!(offset_of!(Request, snr) == REQUEST_SNR);
    assert!(size_of::<Reply>() == REPLY_LEN);
    assert!(offset_of!(Reply, request) == REPLY_REQUEST);
    assert!(offset_of!(Reply, result) == REPLY_RESULT);
    assert!(size_of::<GrayRequest>() == GRAY_REQUEST_LEN);
    assert!(offset_of!(GrayRequest, from) == GRAY_REQUEST_FROM);
    assert!(offset_of!(GrayRequest, to) == GRAY_REQUEST_TO);
    assert!(offset_of!(GrayRequest, gray) == GRAY_REQUEST_GRAY);
    assert!(size_of::<GrayReply>() == GRAY_REPLY_LEN);
    assert!(offset_of!(GrayReply, request) == GRAY_REPLY_REQUEST);
    assert!(offset_of!(GrayReply, result) == GRAY_REPLY_RESULT);
};

/// One update of a direction of a link in wmediumd, as the testbed sends them, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkUpdate {
    /// Its SNR.
    Snr(SnrUpdate),
    /// Whether it loses its unicast data frames.
    Gray(GrayUpdate),
}

impl LinkUpdate {
    /// The direction: the transmitting station, then the receiving one.
    #[must_use]
    pub(crate) const fn direction(&self) -> (MacAddress, MacAddress) {
        match self {
            Self::Snr(update) => (update.from, update.to),
            Self::Gray(update) => (update.from, update.to),
        }
    }
}

/// One direction of a link in wmediumd: frames from `from`'s station to `to`'s get `snr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SnrUpdate {
    /// The transmitting station: a radio's 04 §9 MAC.
    pub(crate) from: MacAddress,
    /// The receiving station.
    pub(crate) to: MacAddress,
    /// The SNR over 20 MHz (ADR-087).
    pub(crate) snr: Snr,
}

impl SnrUpdate {
    /// The request.
    #[must_use]
    pub(crate) const fn request(&self) -> [u8; REQUEST_LEN] {
        transmute!(Request {
            kind: ONE_WAY_SNR_UPDATE_REQUEST,
            from: self.from.octets(),
            to: self.to.octets(),
            snr: I32::new(self.snr.db()),
        })
    }
}

/// Whether one direction of a link in wmediumd loses its unicast data frames: on a gray one every
/// try of one is lost, never acknowledged, while its other frames keep its SNR (ADR-204).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GrayUpdate {
    /// The transmitting station: a radio's 04 §9 MAC.
    pub(crate) from: MacAddress,
    /// The receiving station.
    pub(crate) to: MacAddress,
    /// What the direction does with its unicast data frames.
    pub(crate) unicast_data: UnicastData,
}

impl GrayUpdate {
    /// The request.
    #[must_use]
    pub(crate) const fn request(&self) -> [u8; GRAY_REQUEST_LEN] {
        transmute!(GrayRequest {
            kind: ONE_WAY_GRAY_UPDATE_REQUEST,
            from: self.from.octets(),
            to: self.to.octets(),
            // The patch's byte: 1 gray, 0 not.
            gray: match self.unicast_data {
                UnicastData::Lost => 1,
                UnicastData::Carried => 0,
            },
        })
    }
}

/// What an SNR update's reply says about its request.
///
/// # Errors
/// [`WserverError`] when the reply answers another request, or refuses this one.
fn check_reply(request: &[u8; REQUEST_LEN], reply: &[u8; REPLY_LEN]) -> Result<(), WserverError> {
    let reply: &Reply = transmute_ref!(reply);
    if reply.kind != ONE_WAY_SNR_UPDATE_RESPONSE || reply.request.as_bytes() != request {
        return Err(WserverError::Mismatch);
    }
    taken(reply.result)
}

/// What a gray update's reply says about its request.
///
/// # Errors
/// [`WserverError`] when the reply answers another request, or refuses this one.
fn check_gray_reply(
    request: &[u8; GRAY_REQUEST_LEN],
    reply: &[u8; GRAY_REPLY_LEN],
) -> Result<(), WserverError> {
    let reply: &GrayReply = transmute_ref!(reply);
    if reply.kind != ONE_WAY_GRAY_UPDATE_RESPONSE || reply.request.as_bytes() != request {
        return Err(WserverError::Mismatch);
    }
    taken(reply.result)
}

/// Whether a reply's result says wmediumd took its request.
///
/// # Errors
/// [`WserverError`] for any result but success.
const fn taken(result: u8) -> Result<(), WserverError> {
    match result {
        SUCCESS => Ok(()),
        STATION_NOT_FOUND => Err(WserverError::StationNotFound),
        WRONG_MODE => Err(WserverError::WrongMode),
        other => Err(WserverError::Result(other)),
    }
}

/// Why wmediumd did not take an update.
#[derive(Debug, Error)]
pub enum WserverError {
    /// A station of the link is not in wmediumd's configuration.
    #[error("wmediumd does not have a station of the link")]
    StationNotFound,
    /// wmediumd does not run in SNR mode.
    #[error("wmediumd does not run in SNR mode")]
    WrongMode,
    /// A result the request does not have.
    #[error("wmediumd answered with result {0}")]
    Result(u8),
    /// The reply answers another request.
    #[error("wmediumd's reply does not answer the request")]
    Mismatch,
    /// The connection to the socket failed.
    #[error("the connection to {}", .socket.display())]
    Io {
        /// The socket.
        socket: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

impl WserverError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::StationNotFound => "wserver-station-not-found",
            Self::WrongMode => "wserver-wrong-mode",
            Self::Result(_) => "wserver-result",
            Self::Mismatch => "wserver-mismatch",
            Self::Io { .. } => "wserver-io",
        }
    }
}

/// A connection to wmediumd's wserver socket that sends updates, each waiting for its reply.
#[derive(Debug)]
pub(crate) struct Wserver {
    socket: PathBuf,
    stream: UnixStream,
}

impl Wserver {
    /// Connects to the socket.
    ///
    /// # Errors
    /// [`WserverError::Io`] when it cannot.
    pub(crate) async fn connect(socket: &Path) -> Result<Self, WserverError> {
        let stream = UnixStream::connect(socket)
            .await
            .map_err(|source| WserverError::Io {
                socket: socket.to_owned(),
                source,
            })?;
        Ok(Self {
            socket: socket.to_owned(),
            stream,
        })
    }

    /// Sends `updates` in order, each after the reply to the one before.
    ///
    /// # Errors
    /// [`WserverError`] at the first update wmediumd does not take, or when the connection fails.
    pub(crate) async fn send(&mut self, updates: &[LinkUpdate]) -> Result<(), WserverError> {
        for update in updates {
            match update {
                LinkUpdate::Snr(update) => {
                    let request = update.request();
                    let reply = self.exchange::<REQUEST_LEN, REPLY_LEN>(&request).await?;
                    check_reply(&request, &reply)?;
                }
                LinkUpdate::Gray(update) => {
                    let request = update.request();
                    let reply = self
                        .exchange::<GRAY_REQUEST_LEN, GRAY_REPLY_LEN>(&request)
                        .await?;
                    check_gray_reply(&request, &reply)?;
                }
            }
        }
        Ok(())
    }

    /// Writes `request` and reads its reply, `M` bytes.
    ///
    /// # Errors
    /// [`WserverError::Io`] when the connection fails: a wmediumd that cannot take a request and
    /// closes the connection without a reply, as it does when it runs out of memory, too.
    async fn exchange<const N: usize, const M: usize>(
        &mut self,
        request: &[u8; N],
    ) -> Result<[u8; M], WserverError> {
        let mut reply = [0_u8; M];
        let exchanged = async {
            self.stream.write_all(request).await?;
            self.stream.read_exact(&mut reply).await.map(drop)
        };
        exchanged.await.map_err(|source| WserverError::Io {
            socket: self.socket.clone(),
            source,
        })?;
        Ok(reply)
    }
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
