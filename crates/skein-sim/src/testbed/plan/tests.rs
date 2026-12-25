// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the names and addresses of the testbed (ADR-093, 04 §9).

use skein_common::testing::{mac, node_id};
use strum::VariantArray;

use super::*;

/// `NL80211_WIPHY_NAME_MAXLEN` (`include/uapi/linux/nl80211.h`): longer radio names are refused.
const WIPHY_NAME_MAX: usize = 64;

#[test]
fn node_7_gets_its_names_and_the_04_section_9_addresses() {
    let plan = Plan::of_nodes([(node_id(7), Some(EudLink::Detached))]);
    let node = &plan.nodes()[0];
    assert_eq!(node.netns().to_string(), "skein-7");
    assert_eq!(
        node.namespaces().map(|n| n.to_string()).collect::<Vec<_>>(),
        ["skein-7", "skein-7-eud"]
    );
    let radios: Vec<(String, MacAddress)> = node
        .radios()
        .into_iter()
        .map(|r| (r.to_string(), r.address()))
        .collect();
    assert_eq!(
        radios,
        [
            ("skein-7-mesh24".to_owned(), mac("02:73:00:07:00:24")),
            ("skein-7-mesh5".to_owned(), mac("02:73:00:07:00:05")),
        ]
    );
    let link = node.eud_link().expect("an EUD");
    let end = |end: VethEnd| {
        (
            end.netns(),
            end.name(),
            end.address(),
            end.ip(),
            end.state(),
        )
    };
    assert_eq!(
        end(link.node_end()),
        (
            Netns::Node(node_id(7)),
            IfName::new("usb0"),
            mac("02:73:00:07:00:0e"),
            None,
            LinkState::Down,
        )
    );
    assert_eq!(
        end(link.eud_end()),
        (
            Netns::Eud(node_id(7)),
            IfName::new("eth0"),
            mac("02:73:00:07:00:0f"),
            Some(std::net::Ipv4Addr::new(10, 73, 7, 100)),
            LinkState::Down,
        )
    );
    // The first address of the node's EUD pool, in the mesh subnet, until DHCP (S3.11).
    assert_eq!(link.eud_end().prefix_length(), 16);
    assert_eq!(
        eud_address(node_id(7)),
        std::net::Ipv4Addr::new(10, 73, 7, 100)
    );
}

#[test]
fn an_attached_eud_is_up_and_a_node_without_an_eud_has_one_namespace_and_no_link() {
    let plan = Plan::of_nodes([(node_id(2), None), (node_id(1), Some(EudLink::Attached))]);
    let [first, second] = plan.nodes() else {
        panic!("two nodes: {plan:?}");
    };
    assert_eq!(
        (first.id(), second.id()),
        (node_id(1), node_id(2)),
        "in ID order"
    );
    let link = first.eud_link().expect("an EUD");
    assert_eq!(
        (link.eud_end().state(), link.node_end().state()),
        (LinkState::Up, LinkState::Down),
        "the node brings its own end up"
    );
    assert_eq!(second.eud_link(), None);
    assert_eq!(
        second.namespaces().collect::<Vec<_>>(),
        [Netns::Node(node_id(2))]
    );
}

#[test]
fn every_container_boots_the_runs_system_and_passphrase_with_its_own_node_toml() {
    let plan = Plan::of_nodes([(node_id(9), None), (node_id(3), Some(EudLink::Attached))]);
    let containers: Vec<(NodeId, &str)> = plan
        .containers()
        .map(|c| (c.node(), c.node_toml().as_str()))
        .collect();
    assert_eq!(
        containers,
        [
            (node_id(3), "[node]\nid = 3\n"),
            (node_id(9), "[node]\nid = 9\n")
        ],
        "in ID order"
    );
    for container in plan.containers() {
        assert_eq!(
            container.system().path(),
            std::path::Path::new("/nix/store/test-nixos-system-skein-sim")
        );
        assert_eq!(
            container.passphrase().expose_secret().as_bytes(),
            TEST_PASSPHRASE
        );
    }
}

#[test]
fn a_plan_never_shows_its_passphrase() {
    let plan = Plan::of_nodes([(node_id(1), None)]);
    let shown = format!("{plan:?} {:?}", plan.containers().next());
    let secret = std::str::from_utf8(TEST_PASSPHRASE).expect("ASCII");
    assert!(!shown.contains(secret), "{shown}");
}

#[test]
fn a_radio_tells_its_node_and_band_by_its_address() {
    for node in NodeId::all() {
        for &band in Band::VARIANTS {
            let radio = Radio::new(node, band);
            let decoded = radio
                .address()
                .decode()
                .map(|(node, role)| (node, role.band()));
            assert_eq!(decoded, Some((node, Some(band))), "{radio}");
        }
    }
}

#[test]
fn every_name_fits_the_kernel_and_every_namespace_name_parses_back() {
    for node in NodeId::all() {
        for netns in [Netns::Node(node), Netns::Eud(node)] {
            assert_eq!(Netns::parse(&netns.to_string()), Some(netns), "{netns}");
        }
        for &band in Band::VARIANTS {
            let name = Radio::new(node, band).to_string();
            assert!(name.len() <= WIPHY_NAME_MAX, "{name}");
            // cfg80211 refuses `phy<N>` names (cfg80211_dev_check_name).
            assert!(!name.starts_with("phy"), "{name}");
        }
    }
}

#[test]
fn an_interface_name_is_what_the_kernel_takes_in_ascii() {
    for (name, valid) in [
        ("usb0", true),
        ("eth0", true),
        ("fifteen-bytes-x", true),
        ("...", true),
        ("sixteen-bytes-xx", false),
        ("", false),
        (".", false),
        ("..", false),
        ("a/b", false),
        ("a:b", false),
        ("a b", false),
        ("a\tb", false),
        ("a\0b", false),
        ("bàd", false),
    ] {
        assert_eq!(is_interface_name(name.as_bytes()), valid, "{name:?}");
    }
    assert_eq!(
        (NODE_EUD_PORT.as_str(), EUD_INTERFACE.to_string().as_str()),
        ("usb0", "eth0")
    );
}

#[test]
fn only_names_skein_sim_gives_are_its_leftovers() {
    for name in [
        "skein-0",
        "skein-255",
        "skein-07",
        "skein-+7",
        "skein- 7",
        "skein-",
        "skein--eud",
        "skein-7-eud-eud",
        "skein-7-EUD",
        "skein-7-mesh24",
        "Skein-7",
        "skein-7x",
        "ns1",
    ] {
        assert_eq!(Netns::parse(name), None, "{name}");
    }
}
