// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! rtnetlink's requests this crate makes: a link's index by its name, as batman-adv's dumps name
//! their mesh interface by it (the simulator's metrics now, linkd's later, S4.07).

use futures::TryStreamExt as _;
use skein_common::radio::{IfIndex, IfName};

use crate::{Connection, GONE, NetlinkError, Rtnetlink};

/// The index of the link named `name` in the namespace `connection`'s socket is in; `None` if no
/// link has that name (the kernel refuses the request with [`GONE`]), as a node that is off or
/// booting has no `bat0`. The kernel numbers no link 0, so a reply that did is none either.
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the request otherwise, and
/// [`NetlinkError::Exchange`] if it could not be sent or its reply received.
pub async fn link_index(
    connection: &Connection<Rtnetlink>,
    name: IfName,
) -> Result<Option<IfIndex>, NetlinkError> {
    let mut links = connection
        .handle()
        .link()
        .dump()
        .match_name(name.as_str())
        .execute();
    match links.try_next().await.map_err(NetlinkError::from) {
        Ok(link) => Ok(link.and_then(|link| IfIndex::try_from(link.header.index).ok())),
        Err(NetlinkError::Refused(GONE)) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
