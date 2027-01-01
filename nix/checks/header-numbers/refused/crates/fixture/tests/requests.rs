// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A test-only file, by its directory: `checks.header-numbers` leaves its typed numbers alone.

use skein_netlink::batman::Batadv;
use skein_netlink::genl::{AttributeType, Command};

#[test]
fn an_inline_typed_number_in_an_integration_test_is_no_problem() {
    let _ = (
        Command::<Batadv>::new(8, "COMMAND"),
        AttributeType::<Batadv>::new(3, "ATTRIBUTE"),
    );
}
