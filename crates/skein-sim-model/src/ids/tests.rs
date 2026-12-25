// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of links between nodes.

use skein_common::testing::node_id;

use super::*;

#[test]
fn a_link_is_the_same_from_either_end_and_never_from_a_node_to_itself() {
    let link = Link::new(node_id(4), node_id(1)).expect("two nodes");
    assert_eq!(Link::new(node_id(1), node_id(4)), Some(link));
    assert_eq!(link.nodes(), [node_id(1), node_id(4)]);
    assert_eq!(link.to_string(), "1–4");
    assert_eq!(Link::new(node_id(3), node_id(3)), None);
}
