// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A network interface's name, checked as the kernel checks it.

use std::fmt;

/// `IFNAMSIZ` (`include/uapi/linux/if.h`): an interface name's bytes and their NUL.
const IFNAMSIZ: usize = 16;

/// A network interface's name: what the kernel's `dev_valid_name` (`net/core/dev.c`) accepts, but
/// ASCII only: 1 to `IFNAMSIZ` − 1 printable ASCII bytes without `/` or `:`, and not `.` or `..`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IfName(&'static str);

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
        assert!(
            is_interface_name(name.as_bytes()),
            "not an interface name (dev_valid_name)"
        );
        Self(name)
    }

    /// The name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for IfName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Whether `name` is an [`IfName`].
const fn is_interface_name(name: &[u8]) -> bool {
    if name.is_empty() || name.len() >= IFNAMSIZ || matches!(name, [b'.'] | [b'.', b'.']) {
        return false;
    }
    let mut rest = name;
    while let [byte, tail @ ..] = rest {
        if !byte.is_ascii_graphic() || *byte == b'/' || *byte == b':' {
            return false;
        }
        rest = tail;
    }
    true
}

#[cfg(test)]
mod tests;
