// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::{DataFrame, Header, NoDataHeader};

impl<'p> DataFrame<'p> {
    /// The data frame whose first bytes are `prefix`, as [`classify`] reads one.
    ///
    /// # Errors
    /// [`NoDataHeader`] for fewer bytes than its header takes, or a protected frame without its
    /// CCMP header.
    pub(crate) fn parse(prefix: &'p [u8]) -> Result<Self, NoDataHeader> {
        let short = NoDataHeader::Short(prefix.len());
        let (header, rest) = Header::parse(prefix).ok_or(short)?;
        Self::after(header, rest, prefix.len())
    }
}
