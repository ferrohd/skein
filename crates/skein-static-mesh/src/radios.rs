// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The node's radios, by permanent address. hwsim radios support every band, so the simulator gives
//! each radio the address of its band (ADR-093), and the node finds a band's radio by it.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use skein_common::identity::{MacAddress, MacParseError, WIPHY_PERMANENT_ADDRESS};
use thiserror::Error;

/// A wiphy name the setup script takes as one word: ASCII letters, digits, `.`, `_` and `-`.
/// `static-mesh.env` holds it unquoted, for a shell and for systemd's `EnvironmentFile=` alike.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct WiphyName(String);

/// A wiphy name that is not one word for the setup script.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0:?} is not one word of ASCII letters, digits, `.`, `_` and `-`")]
pub(crate) struct NotOneWord(OsString);

impl TryFrom<OsString> for WiphyName {
    type Error = NotOneWord;

    fn try_from(name: OsString) -> Result<Self, Self::Error> {
        match name.into_string() {
            Ok(name)
                if !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) =>
            {
                Ok(Self(name))
            }
            Ok(name) => Err(NotOneWord(name.into())),
            Err(name) => Err(NotOneWord(name)),
        }
    }
}

impl fmt::Display for WiphyName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A radio: its wiphy name and permanent address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Radio {
    /// The wiphy name, which `iw phy` takes.
    pub(crate) name: WiphyName,
    /// The permanent address.
    pub(crate) address: MacAddress,
}

/// A wiphy [`list`] leaves out, and why.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum LeftOut {
    /// Its name is not one word for the setup script.
    #[error(transparent)]
    Name(NotOneWord),
    /// Its permanent address does not parse.
    #[error("{name}'s address")]
    Address {
        /// The radio.
        name: WiphyName,
        /// Why.
        #[source]
        source: MacParseError,
    },
}

/// What [`list`] found: the radios by name, and the wiphys it left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Listing {
    /// The radios, ordered by name.
    pub(crate) radios: Vec<Radio>,
    /// The wiphys that are not radios the setup can use.
    pub(crate) left_out: Vec<LeftOut>,
}

/// A file of the radios' directory that cannot be read.
#[derive(Debug, Error)]
#[error("cannot read {}", path.display())]
pub(crate) struct ListError {
    /// The file.
    pub(crate) path: PathBuf,
    /// Why.
    #[source]
    pub(crate) source: io::Error,
}

/// Lists the radios in `dir`: on a node, [`WIPHYS_DIR`](skein_common::identity::WIPHYS_DIR), which
/// lists the wiphys of the node's network namespace.
///
/// # Errors
/// [`ListError`] when `dir` or an address cannot be read.
pub(crate) fn list(dir: &Path) -> Result<Listing, ListError> {
    let failed = |path: &Path| {
        let path = path.to_owned();
        move |source| ListError { path, source }
    };
    let mut listing = Listing {
        radios: Vec::new(),
        left_out: Vec::new(),
    };
    for entry in fs::read_dir(dir).map_err(failed(dir))? {
        let entry = entry.map_err(failed(dir))?;
        let name = match WiphyName::try_from(entry.file_name()) {
            Ok(name) => name,
            Err(not_one_word) => {
                listing.left_out.push(LeftOut::Name(not_one_word));
                continue;
            }
        };
        let path = entry.path().join(WIPHY_PERMANENT_ADDRESS);
        let text = fs::read_to_string(&path).map_err(failed(&path))?;
        match text.trim().parse() {
            Ok(address) => listing.radios.push(Radio { name, address }),
            Err(source) => listing.left_out.push(LeftOut::Address { name, source }),
        }
    }
    listing.radios.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(listing)
}

#[cfg(test)]
mod tests;
