// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's wserver protocol (08 §2.3, ADR-105): the one request skein-sim sends,
//! `ONE_WAY_SNR_UPDATE`, Skein's patch to the fork (ADR-087), which sets one direction of a link.
//!
//! The wire format is the fork's `wmediumd/wserver_messages.h` at the pinned commit with Skein's
//! patches (`nix/pkgs/wmediumd`): packed structs in network byte order. Its numbers are each a
//! constant whose doc comment starts with its C name, or, for the messages' sizes and their fields'
//! offsets, with its `sizeof` or `offsetof`, asserted against that header by
//! `checks.header-numbers`. A request starts with its type; its reply has the type + 1, echoes the
//! request and ends with a result. The run is in SNR mode, where the fork answers `ERRPROB_UPDATE`
//! and `POSITION_UPDATE` with "wrong mode", so they are not sent.

use std::io;
use std::path::{Path, PathBuf};

use skein_common::identity::MacAddress;
use skein_sim_model::link::Snr;
use thiserror::Error;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;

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

/// `WUPDATE_SUCCESS`.
const SUCCESS: u8 = 0;
/// `WUPDATE_INTF_NOTFOUND`.
const STATION_NOT_FOUND: u8 = 1;
/// `WUPDATE_WRONG_MODE`.
const WRONG_MODE: u8 = 3;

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
    pub(crate) fn request(&self) -> [u8; REQUEST_LEN] {
        let mut bytes = [0_u8; REQUEST_LEN];
        bytes[0] = ONE_WAY_SNR_UPDATE_REQUEST;
        bytes[REQUEST_FROM..REQUEST_TO].copy_from_slice(&self.from.octets());
        bytes[REQUEST_TO..REQUEST_SNR].copy_from_slice(&self.to.octets());
        bytes[REQUEST_SNR..].copy_from_slice(&self.snr.db().to_be_bytes());
        bytes
    }
}

/// What a reply says about its request.
///
/// # Errors
/// [`WserverError`] when the reply answers another request, or refuses this one.
fn check_reply(request: &[u8; REQUEST_LEN], reply: &[u8; REPLY_LEN]) -> Result<(), WserverError> {
    let (head, result) = reply.split_at(REPLY_RESULT);
    if head[0] != ONE_WAY_SNR_UPDATE_RESPONSE || head[REPLY_REQUEST..] != request[..] {
        return Err(WserverError::Mismatch);
    }
    match result[0] {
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

    /// A connection over `stream`, for tests that need one but send nothing.
    #[cfg(test)]
    pub(super) fn over(stream: UnixStream) -> Self {
        Self {
            socket: PathBuf::from("test"),
            stream,
        }
    }

    /// Sends `updates` in order, each after the reply to the one before.
    ///
    /// # Errors
    /// [`WserverError`] at the first update wmediumd does not take, or when the connection fails.
    pub(crate) async fn send(&mut self, updates: &[SnrUpdate]) -> Result<(), WserverError> {
        for update in updates {
            let request = update.request();
            let mut reply = [0_u8; REPLY_LEN];
            let exchanged = async {
                self.stream.write_all(&request).await?;
                self.stream.read_exact(&mut reply).await.map(drop)
            };
            exchanged.await.map_err(|source| WserverError::Io {
                socket: self.socket.clone(),
                source,
            })?;
            check_reply(&request, &reply)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
