// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a link's index by its name, against the kernel of the namespace the tests run in.

use skein_common::radio::IfName;
use skein_common::testing::if_index;
use tokio::runtime::Handle;

use super::*;
use crate::Opened;

/// The loopback's index in every network namespace: `LOOPBACK_IFINDEX`, 1
/// (`include/net/net_namespace.h`), which the kernel gives `lo` first. `checks.header-numbers`
/// does not assert it, as `net_namespace.h` is not a uapi header; the doc starts otherwise on
/// purpose.
const LOOPBACK: u32 = 1;

#[tokio::test]
async fn a_link_is_found_by_its_name_and_a_name_no_link_has_is_no_link() {
    let connection = Opened::<Rtnetlink>::open(&Handle::current())
        .expect("an rtnetlink socket")
        .spawn();
    assert_eq!(
        link_index(&connection, IfName::new("lo"))
            .await
            .expect("a reply"),
        Some(if_index(LOOPBACK))
    );
    assert_eq!(
        link_index(&connection, IfName::new("skein-none"))
            .await
            .expect("a reply"),
        None
    );
    connection.close().await.expect("closed");
}
