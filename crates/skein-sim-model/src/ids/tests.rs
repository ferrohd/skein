// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of links between nodes.

use super::*;

fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("test node ID")
}

#[test]
fn a_link_is_the_same_from_either_end_and_never_from_a_node_to_itself() {
    let link = Link::new(id(4), id(1)).expect("two nodes");
    assert_eq!(Link::new(id(1), id(4)), Some(link));
    assert_eq!(link.nodes(), [id(1), id(4)]);
    assert_eq!(link.to_string(), "1–4");
    assert_eq!(Link::new(id(3), id(3)), None);
}
