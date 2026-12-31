// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the traffic's draws against the golden vectors of `tools/link-budget-reference`.

use serde_json::Value as Json;
use skein_common::testing::node_id;

use super::*;

const VECTORS: &str = include_str!("../../../../tests/fixtures/link-budget-v1.json");

fn number(case: &Json, key: &str) -> u64 {
    case[key].as_u64().unwrap_or_else(|| panic!("{key}"))
}

#[test]
fn phases_and_rtp_starts_are_the_references() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    let cases = json["traffic"].as_array().expect("traffic");
    assert_eq!(cases.len(), 5);
    for case in cases {
        let seed = Seed::from(number(case, "seed"));
        let flow = FlowIndex::from(u32::try_from(number(case, "flow")).expect("an index"));
        let node = NodeId::new(u8::try_from(number(case, "node")).expect("a byte")).expect("ID");
        let every = PositiveSeconds::try_from(Duration::from_nanos(number(case, "periodNs")))
            .expect("a period above 0");
        let phase = report_phase(seed, flow, node, every);
        assert_eq!(
            phase,
            Duration::from_nanos(number(case, "phaseNs")),
            "{case}"
        );
        assert!(phase < every.get(), "{case}");
        let rtp = &case["rtp"];
        assert_eq!(
            rtp_start(seed, flow, node),
            RtpStart {
                ssrc: u32::try_from(number(rtp, "ssrc")).expect("32 bits"),
                sequence: u16::try_from(number(rtp, "sequence")).expect("16 bits"),
                timestamp: u32::try_from(number(rtp, "timestamp")).expect("32 bits"),
            },
            "{case}"
        );
    }
}

#[test]
fn each_flow_and_node_draws_its_own_phase() {
    let every = PositiveSeconds::try_from(Duration::from_secs(30)).expect("30 s");
    let (first, second) = (FlowIndex::from(0), FlowIndex::from(1));
    let phases = [
        report_phase(Seed::from(1), first, node_id(1), every),
        report_phase(Seed::from(1), first, node_id(4), every),
        report_phase(Seed::from(1), second, node_id(1), every),
        report_phase(Seed::from(2), first, node_id(1), every),
    ];
    for (i, a) in phases.iter().enumerate() {
        for b in &phases[i + 1..] {
            assert_ne!(a, b);
        }
    }
}
