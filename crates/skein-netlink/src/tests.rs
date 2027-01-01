// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the crate's public API as a whole: every future it returns is `Send`.

use std::os::fd::BorrowedFd;

use skein_common::radio::{Band, IfName};
use skein_common::testing::if_index;

use super::*;
use crate::batman::Originators;
use crate::genl::Dump as _;
use crate::nl80211::{Interface, Wiphy};
use crate::testing::interface;

/// That `_future` is `Send`: it only has to compile.
const fn is_send<T: Send>(_future: &T) {}

/// Every future the crate's public API returns is `Send`, so a caller can spawn it: `tokio::spawn`,
/// a `JoinSet` and skein-runtime's supervised tasks take `Send` futures, on the `current_thread`
/// runtime every binary runs too (ADR-206 item 2) (`api-types-send`). A compile-time test, whose
/// futures are made and never polled.
#[expect(
    dead_code,
    reason = "a compile-time test: it is type-checked, never run"
)]
fn every_public_future_is_send(
    handle: &GenericHandle,
    generic: Connection<GenericNetlink>,
    route: &Connection<Rtnetlink>,
    rtnl: Connection<Rtnetlink>,
    netns: BorrowedFd<'_>,
    wiphy: Wiphy,
) {
    let mesh = if_index(1);
    let mesh24: Interface = interface(Band::Mesh24, mesh, None);
    is_send(&genl::dump(handle, &Originators::of(mesh)));
    is_send(&genl::acknowledged(handle, Originators::of(mesh).request()));
    is_send(&nl80211::interface_dump(handle));
    is_send(&nl80211::station_dump(handle, mesh24));
    is_send(&nl80211::wiphy_dump(handle, wiphy));
    is_send(&nl80211::move_wiphy(handle, wiphy, netns));
    is_send(&route::link_index(route, IfName::new("bat0")));
    is_send(&generic.close());
    is_send(&rtnl.close());
}
