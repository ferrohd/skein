// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The daemons' sockets (07 §7): each [`Service`]'s [`SocketPath`] under `/run/skein`.

use std::io;
use std::os::unix::net::SocketAddr;
use std::path::{Path, PathBuf};

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// Where the daemons' sockets are: `/run/skein/<service>.sock` (07 §7).
const RUN_DIR: &str = "/run/skein";

/// A daemon with a socket: 07 §7's services, the plan's word for them. The text form is its name
/// in its socket's path and its metrics' prefix (`skein_<service>_`, ADR-206 item 6).
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    /// `skein-radiod`, the radios (07 §7.6).
    #[strum(to_string = "radiod")]
    Radiod,
    /// `skein-linkd`, the links (07 §7.7).
    #[strum(to_string = "linkd")]
    Linkd,
    /// `skein-gossipd`, the node table (07 §7.5).
    #[strum(to_string = "gossipd")]
    Gossipd,
    /// `skein-pttd`, voice (07 §7.1).
    #[strum(to_string = "pttd")]
    Pttd,
    /// `skein-videod`, video (07 §7.2).
    #[strum(to_string = "videod")]
    Videod,
    /// `skein-cotd`, CoT (07 §7.3).
    #[strum(to_string = "cotd")]
    Cotd,
    /// `skein-eudd`, the EUD link (07 §7.4).
    #[strum(to_string = "eudd")]
    Eudd,
}

impl TextForm for Service {
    const WHAT: &'static str = "service";
}

impl Service {
    /// Its socket: `/run/skein/<service>.sock` (07 §7), absolute and short enough for a socket
    /// address (a test over every service).
    #[must_use]
    pub fn socket_path(self) -> SocketPath {
        SocketPath(Path::new(RUN_DIR).join(format!("{self}.sock")))
    }
}

/// A path a Unix socket can be bound to and reached at: absolute, and a socket address
/// (`sockaddr_un`: no NUL byte, shorter than its `sun_path`). A [`Service`]'s, or a test's in a
/// temporary directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SocketPath(PathBuf);

impl SocketPath {
    /// The path.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl TryFrom<PathBuf> for SocketPath {
    type Error = SocketPathError;

    fn try_from(path: PathBuf) -> Result<Self, SocketPathError> {
        if !path.is_absolute() {
            return Err(SocketPathError::Relative { path });
        }
        match SocketAddr::from_pathname(&path) {
            Ok(_address) => Ok(Self(path)),
            Err(source) => Err(SocketPathError::Unaddressable { path, source }),
        }
    }
}

impl AsRef<Path> for SocketPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// Why a path is no [`SocketPath`].
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(SocketPathErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`SocketPathError`]: its label in logs."
)]
pub enum SocketPathError {
    /// It is relative, so it would depend on the working directory.
    #[error("the socket path {} is relative", path.display())]
    #[strum_discriminants(strum(to_string = "relative-socket-path"))]
    Relative {
        /// The path.
        path: PathBuf,
    },
    /// It is no socket address: too long for `sun_path`, or with a NUL byte.
    #[error("the socket path {} is no socket address", path.display())]
    #[strum_discriminants(strum(to_string = "unaddressable-socket-path"))]
    Unaddressable {
        /// The path.
        path: PathBuf,
        /// Why, as std's `SocketAddr::from_pathname` says.
        #[source]
        source: io::Error,
    },
}

impl TextForm for SocketPathErrorKind {
    const WHAT: &'static str = "socket path error";
}

impl HasKind for SocketPathError {
    type Kind = SocketPathErrorKind;

    fn kind(&self) -> SocketPathErrorKind {
        self.into()
    }
}

#[cfg(test)]
mod tests;
