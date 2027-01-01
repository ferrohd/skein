// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `node.toml`'s revision (ADR-182 item 4), taken by [`load`](crate::load) from the bytes it reads.

use std::fmt;

use sha2::{Digest, Sha256};

/// `node.toml`'s revision (ADR-182 item 4): the SHA-256 of its bytes, whatever they hold. The same
/// file has the same revision after a restart of radiod, so a client's `If-Match` outlives one; its
/// text is the digest's 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision([u8; 32]);

impl Revision {
    /// The revision of the file whose bytes are `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

impl fmt::Display for Revision {
    /// The digest's 64 lowercase hex digits.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Revision({self})")
    }
}

#[cfg(test)]
mod tests;
