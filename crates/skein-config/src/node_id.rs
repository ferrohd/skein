// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The node-ID suggestion `node-id-v1` (ADR-079): a stable value derived from the hardware that
//! the dashboard offers at provisioning. It is never used without the operator (or the image)
//! setting it, because 254 IDs collide often between nodes (5.8 % for 6 nodes, 54 % for 20).

use std::io;
use std::num::{NonZeroU8, NonZeroU64};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use sha2::{Digest, Sha256};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};

/// Domain separation of the suggestion hash (ADR-079).
const DOMAIN: &[u8] = b"skein-node-id-v1";
/// Content of `/etc/machine-id` before systemd initialised it (machine-id(5)).
const UNINITIALIZED: &[u8] = b"uninitialized";

/// Number of node IDs, the modulus of the suggestion (ADR-079).
const NODE_ID_COUNT: NonZeroU8 =
    match NonZeroU8::new(*NodeId::RANGE.end() - *NodeId::RANGE.start() + 1) {
        Some(count) => count,
        None => panic!("there are node IDs"),
    };
/// The first node ID, where the suggestion counts from (ADR-079).
const NODE_ID_FIRST: NonZeroU8 = match NonZeroU8::new(*NodeId::RANGE.start()) {
    Some(first) => first,
    None => panic!("node IDs start above 0"),
};

/// `/etc/machine-id`, the hardware ID of the x86 bench and of sim nodes (ADR-079); the image keeps
/// it in `/persist` (S8.03).
pub const MACHINE_ID_PATH: &str = "/etc/machine-id";

/// A systemd machine ID: 128 bits, written as 32 lowercase hex digits (machine-id(5)); never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MachineId([u8; 16]);

/// Why a machine ID cannot be used.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(MachineIdErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`MachineIdError`]: its label in logs, status and metrics (ADR-216)."
)]
pub enum MachineIdError {
    /// The file could not be read.
    #[error("cannot read {}", path.display())]
    #[strum_discriminants(strum(to_string = "machine-id-io"))]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// systemd has not initialised the machine ID yet.
    #[error("machine ID not initialised yet")]
    #[strum_discriminants(strum(to_string = "machine-id-uninitialized"))]
    Uninitialized,
    /// Not 32 lowercase hex digits.
    #[error("machine ID must be 32 lowercase hex digits")]
    #[strum_discriminants(strum(to_string = "machine-id-malformed"))]
    Malformed,
    /// All zero, which machine-id(5) forbids.
    #[error("machine ID is all zero")]
    #[strum_discriminants(strum(to_string = "machine-id-zero"))]
    AllZero,
}

impl MachineIdError {
    /// Its kind, its label in logs, status and metrics: its discriminant.
    #[must_use]
    pub fn kind(&self) -> MachineIdErrorKind {
        self.into()
    }
}

impl TextForm for MachineIdErrorKind {
    const WHAT: &'static str = "machine ID error kind";
}

impl MachineId {
    /// Parses the content of `/etc/machine-id`: 32 lowercase hex digits and one optional
    /// trailing newline.
    ///
    /// # Errors
    /// [`MachineIdError`] for an uninitialised, malformed or all-zero machine ID.
    pub fn from_file_content(content: &[u8]) -> Result<Self, MachineIdError> {
        let text = content.strip_suffix(b"\n").unwrap_or(content);
        if text == UNINITIALIZED {
            return Err(MachineIdError::Uninitialized);
        }
        // `hex` takes upper case too, which machine-id(5) does not.
        if text.iter().any(u8::is_ascii_uppercase) {
            return Err(MachineIdError::Malformed);
        }
        let mut bytes = [0u8; 16];
        #[expect(
            clippy::map_err_ignore,
            reason = "hex's error stays out of our API (ADR-081); Malformed says what is wrong"
        )]
        hex::decode_to_slice(text, &mut bytes).map_err(|_| MachineIdError::Malformed)?;
        if bytes == [0; 16] {
            return Err(MachineIdError::AllZero);
        }
        Ok(Self(bytes))
    }

    /// The 16 bytes.
    #[must_use]
    pub const fn bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl FromStr for MachineId {
    type Err = MachineIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_file_content(s.as_bytes())
    }
}

/// Reads `/etc/machine-id` (or another path).
///
/// # Errors
/// [`MachineIdError`] if the file cannot be read or does not hold a valid machine ID.
pub fn read_machine_id(path: &Path) -> Result<MachineId, MachineIdError> {
    let content = std::fs::read(path).map_err(|source| MachineIdError::Io {
        path: path.to_owned(),
        source,
    })?;
    MachineId::from_file_content(&content)
}

/// The SoC unique ID as raw bytes; its source on the chosen AM67A kit is fixed at bring-up (G1,
/// S10.01 platform contract). Never empty.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SocUid(Box<[u8]>);

/// An empty SoC unique ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("SoC unique ID must not be empty")]
pub struct SocUidError;

impl TryFrom<Vec<u8>> for SocUid {
    type Error = SocUidError;

    fn try_from(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        if bytes.is_empty() {
            Err(SocUidError)
        } else {
            Ok(Self(bytes.into_boxed_slice()))
        }
    }
}

impl SocUid {
    /// The bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The hardware a node-ID suggestion is derived from (ADR-079).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HardwareId {
    /// The SoC unique ID (evaluation kits, v2 carrier).
    Soc(SocUid),
    /// The systemd machine ID (x86 bench, sim nodes).
    Machine(MachineId),
}

impl HardwareId {
    /// The bytes the suggestion hashes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Soc(uid) => uid.bytes(),
            Self::Machine(id) => id.bytes(),
        }
    }
}

/// The node ID suggested for `hardware` (`node-id-v1`, ADR-079, frozen so the suggestion is the same
/// in every software version):
///
/// ```text
/// N = 1 + (first 8 bytes of SHA-256(b"skein-node-id-v1" ‖ hardware bytes), big-endian) mod 254
/// ```
///
/// The modulo bias is below 2⁻⁵⁶.
///
/// # Panics
/// Never: the first node ID plus a remainder of a division by the number of node IDs is a node ID.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "an invariant: the first node ID plus a remainder of a division by the number of node \
              IDs is a node ID"
)]
pub fn suggest(hardware: &HardwareId) -> NodeId {
    let digest: [u8; 32] = Sha256::new()
        .chain_update(DOMAIN)
        .chain_update(hardware.bytes())
        .finalize()
        .into();
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = digest;
    let index =
        u64::from_be_bytes([b0, b1, b2, b3, b4, b5, b6, b7]) % NonZeroU64::from(NODE_ID_COUNT);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::as_conversions,
        reason = "a remainder of a division by 254 fits in u8"
    )]
    let index = index as u8;
    // At most the first node ID + 253, the last.
    NodeId::new(NODE_ID_FIRST.saturating_add(index).get()).expect("a node ID")
}

#[cfg(test)]
mod tests;
