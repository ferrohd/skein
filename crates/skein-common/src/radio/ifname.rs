// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A network interface's name, checked as the kernel checks it: in a constant when the name is
//! written in the code (`bat0`, `usb0`), by [`IfName::try_from`] when it is read at runtime.

use std::fmt;
use std::str::{self, FromStr};

use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::error::HasKind;
use crate::name::{TextForm, UnknownName};

/// `IFNAMSIZ` (`include/uapi/linux/if.h`): an interface name's bytes and their NUL.
const IFNAMSIZ: usize = 16;

/// A network interface's name: what the kernel's `dev_valid_name` (`net/core/dev.c`) accepts, but
/// ASCII only: 1 to `IFNAMSIZ` − 1 printable ASCII bytes without `/` or `:`, and not `.` or `..`.
/// Held as the kernel holds it (`char name[IFNAMSIZ]` of `struct net_device`): its bytes, then
/// NULs to the end, so it is `Copy` however it was made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IfName([u8; IFNAMSIZ]);

impl IfName {
    /// The name `name`. In a constant, a name the kernel would refuse does not compile:
    ///
    /// ```compile_fail,E0080
    /// use skein_common::radio::IfName;
    /// const TOO_LONG: IfName = IfName::new("sixteen-bytes-xx");
    /// ```
    ///
    /// # Panics
    /// If `name` is not an interface name.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        match Self::parse(name) {
            Ok(name) => name,
            Err(_) => panic!("not an interface name (dev_valid_name)"),
        }
    }

    /// The name.
    ///
    /// # Panics
    /// Never: the name and the NULs after it are ASCII, which is UTF-8.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "an invariant: the only constructor, parse, keeps printable ASCII bytes and NULs, \
                  which are UTF-8; a name given to the kernel is never replaced by a made-up one"
    )]
    pub fn as_str(&self) -> &str {
        str::from_utf8(&self.0)
            .expect("printable ASCII and NULs are UTF-8")
            .trim_end_matches('\0')
    }

    /// `name` if it is an interface name. Its length is checked before its bytes, as
    /// `dev_valid_name` checks them, so a long name with a bad byte is too long.
    const fn parse(name: &str) -> Result<Self, IfNameError> {
        let name = name.as_bytes();
        let mut padded = [0; IFNAMSIZ];
        // At least one byte after the name: its NUL.
        let Some((bytes, [_, ..])) = padded.split_at_mut_checked(name.len()) else {
            return Err(IfNameError::TooLong(name.len()));
        };
        match name {
            [] => return Err(IfNameError::Empty),
            [b'.'] | [b'.', b'.'] => return Err(IfNameError::Dots),
            _ => {}
        }
        let mut rest = name;
        while let [byte, tail @ ..] = rest {
            if !byte.is_ascii_graphic() || *byte == b'/' || *byte == b':' {
                return Err(IfNameError::Byte(*byte));
            }
            rest = tail;
        }
        bytes.copy_from_slice(name);
        Ok(Self(padded))
    }
}

/// A name read at runtime: a node's configuration, a reply. The kernel takes names this refuses
/// (any byte but `/`, `:` and whitespace, UTF-8 among them), so a reply's name that fails here is
/// no name Skein makes, to be skipped, not a malformed reply.
impl TryFrom<&str> for IfName {
    type Error = IfNameError;

    fn try_from(name: &str) -> Result<Self, IfNameError> {
        Self::parse(name)
    }
}

impl FromStr for IfName {
    type Err = IfNameError;

    fn from_str(name: &str) -> Result<Self, IfNameError> {
        Self::parse(name)
    }
}

impl fmt::Display for IfName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for IfName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("IfName").field(&self.as_str()).finish()
    }
}

/// Why a text is no [`IfName`]: the first check it fails, its length's before its bytes', as
/// `dev_valid_name` checks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(IfNameErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of an [`IfNameError`], without its number: its label in logs and metrics \
           (ADR-216)."
)]
pub enum IfNameError {
    /// No byte at all.
    #[error("an empty interface name")]
    #[strum_discriminants(strum(to_string = "interface-name-empty"))]
    Empty,
    /// This many bytes, which leave no room for the NUL in `IFNAMSIZ`.
    #[error(
        "an interface name of {0} bytes, which with its NUL is more than IFNAMSIZ ({IFNAMSIZ})"
    )]
    #[strum_discriminants(strum(to_string = "interface-name-too-long"))]
    TooLong(usize),
    /// `.` or `..`, a directory's name in sysfs.
    #[error("`.` and `..` are no interface names")]
    #[strum_discriminants(strum(to_string = "interface-name-dots"))]
    Dots,
    /// A byte that is not printable ASCII, or is `/` or `:`.
    #[error("an interface name with the byte {0:#04x}: only printable ASCII but `/` and `:`")]
    #[strum_discriminants(strum(to_string = "interface-name-byte"))]
    Byte(u8),
}

impl TextForm for IfNameErrorKind {
    const WHAT: &'static str = "interface name error kind";
}

impl HasKind for IfNameError {
    type Kind = IfNameErrorKind;

    fn kind(&self) -> IfNameErrorKind {
        self.into()
    }
}

#[cfg(test)]
mod tests;
