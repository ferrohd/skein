// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A test-only file, by its name: `checks.header-numbers` leaves its typed numbers alone.

use skein_netlink::batman::Batadv;
use skein_netlink::genl::{AttributeType, Command};

/// Uncited.
const COMMAND: Command<Batadv> = Command::new(8, "COMMAND");

#[test]
fn an_inline_typed_number_in_a_test_file_is_no_problem() {
    let _ = AttributeType::<Batadv>::new(3, "ATTRIBUTE");
}
