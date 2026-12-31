// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! radiod's golden JSON (`skein_api::fixtures::radiod`), written as a server does and read as a
//! client does, through the crate's public API alone: each file is its body's value, both ways,
//! and a body with a key missing or one more is refused, at every level. The values come from the
//! validator through [`convert`], the functions radiod's shell will hold (S3.01m).
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::fmt::Debug;
use std::io;
use std::path::PathBuf;

use rstest::rstest;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use skein_api::fixtures::radiod as golden;
use skein_api::radiod::{
    Action, Assessment, BandState, DownReason, LastPlan, MissingItem, MissingItems, State, Status,
};
use skein_api::testing::{label, revision};
use skein_common::config::{self, ConfigError, Inputs, NODE_PATH};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::regulatory::Band;
use strum::VariantArray;

mod convert;

/// The test nodes' `mesh-passphrase` file: test data, not a secret.
const PASSPHRASE: &[u8] = b"correct horse battery\n";

/// What radiod reports of skein-common's reference node (its `defaults.toml` and `profiles.json`,
/// `skein_common::fixtures`) with this `node.toml` and `mesh-passphrase` file, `None` for a file
/// that does not exist: the validator's assessment, as a body.
fn reference_node(node_toml: Option<&str>, passphrase: Option<&[u8]>) -> Assessment {
    convert::assessment(&config::assess(&Inputs {
        defaults_toml: DEFAULTS_TOML,
        node_toml,
        passphrase,
        profiles_json: PROFILES_JSON,
    }))
}

/// A provisioned reference node, `node` added to its `[node]` table and `extra` after it.
fn provisioned(node: &str, extra: &str) -> Assessment {
    let node_toml = format!("[node]\nid = 7\n{node}\n[mesh]\nname = \"alpha\"\n{extra}");
    reference_node(Some(&node_toml), Some(PASSPHRASE))
}

fn fresh_node() -> Assessment {
    reference_node(None, None)
}

/// A reference node whose `node.toml` has its node ID and mesh name, with no passphrase file yet.
fn passphrase_missing() -> Assessment {
    reference_node(Some("[node]\nid = 7\n[mesh]\nname = \"alpha\"\n"), None)
}

/// A band down because the node lacks `items`.
fn not_provisioned(items: &[MissingItem]) -> BandState {
    BandState::Down(DownReason::NotProvisioned(
        MissingItems::try_from(items.to_vec()).expect("missing items"),
    ))
}

fn ground() -> Assessment {
    provisioned("mounting = \"ground\"", "")
}

const fn status(assessment: Assessment) -> Status {
    Status { assessment }
}

/// `value` is written as `file` and `file` reads as `value`.
#[track_caller]
fn assert_golden<T>(value: &T, file: &str)
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let written = serde_json::to_string_pretty(value).expect("serializes") + "\n";
    assert_eq!(written, file, "written:\n{written}");
    assert_eq!(&serde_json::from_str::<T>(file).expect("parses"), value);
}

#[rstest]
#[case::a_fresh_node(status(fresh_node()), golden::STATUS_FRESH_NODE)]
#[case::the_mounting_unset(status(provisioned("", "")), golden::STATUS_MOUNTING_UNSET)]
#[case::a_ground_node(status(ground()), golden::STATUS_GROUND)]
#[case::an_unreadable_configuration(
    status(Assessment::Unreadable {
        error: convert::config_problem(&ConfigError::Io {
            path: PathBuf::from(NODE_PATH),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        }),
    }),
    golden::STATUS_CONFIG_UNREADABLE
)]
fn a_status_is_its_golden_file(#[case] status: Status, #[case] file: &str) {
    assert_golden(&status, file);
}

#[rstest]
#[case::a_uas_draft(provisioned("mounting = \"uas\"", ""), golden::APPLY_UAS)]
#[case::a_negative_antenna_gain(
    provisioned("mounting = \"ground\"", "[radio.mesh24]\nantenna_gain_dbi = -1.0\n"),
    golden::APPLY_NEGATIVE_GAIN
)]
#[case::a_profile_not_shipped(
    provisioned("profile = \"fcc\"", ""),
    golden::APPLY_PROFILE_NOT_SHIPPED
)]
#[case::a_draft_before_the_passphrase(passphrase_missing(), golden::APPLY_PASSPHRASE_MISSING)]
fn an_apply_reply_is_its_golden_file(#[case] reply: Assessment, #[case] file: &str) {
    assert_golden(&reply, file);
}

#[rstest]
#[case::a_fresh_node(
    State {
        revision: None,
        desired: fresh_node(),
        plan: LastPlan { outcome: label("nothing-to-do"), actions: Vec::new() },
    },
    golden::STATE_FRESH_NODE
)]
#[case::a_plan_of_actions(
    State {
        revision: Some(revision("9f86d081884c7d65")),
        desired: ground(),
        plan: LastPlan {
            outcome: label("out-of-sync"),
            actions: vec![
                Action {
                    band: None,
                    action: label("set-regdomain"),
                    reason: label("regdomain-differs"),
                },
                Action {
                    band: Some(Band::Mesh24),
                    action: label("join-mesh"),
                    reason: label("mesh-not-joined"),
                },
                Action {
                    band: Some(Band::Mesh5),
                    action: label("create-interface"),
                    reason: label("interface-missing"),
                },
            ],
        },
    },
    golden::STATE_PLAN
)]
fn a_state_is_its_golden_file(#[case] state: State, #[case] file: &str) {
    assert_golden(&state, file);
}

/// What the configurations of the golden files let each band do, so a file made from the wrong
/// configuration fails here as well as against its file.
#[rstest]
#[case::a_fresh_node_lacks_every_item(
    fresh_node(),
    not_provisioned(MissingItem::VARIANTS),
    not_provisioned(MissingItem::VARIANTS)
)]
#[case::a_draft_before_the_passphrase_lacks_it(
    passphrase_missing(),
    not_provisioned(&[MissingItem::Passphrase]),
    not_provisioned(&[MissingItem::Passphrase])
)]
#[case::the_mounting_unset_keeps_mesh5_down(
    provisioned("", ""),
    BandState::Run,
    BandState::Down(DownReason::MountingUnset)
)]
#[case::uas_forbids_mesh5(
    provisioned("mounting = \"uas\"", ""),
    BandState::Run,
    BandState::Down(DownReason::MountingForbids)
)]
#[case::a_negative_gain_takes_its_band_down_alone(
    provisioned("mounting = \"ground\"", "[radio.mesh24]\nantenna_gain_dbi = -1.0\n"),
    BandState::Down(DownReason::Antenna),
    BandState::Run
)]
#[case::a_profile_not_shipped_keeps_both_down(
    provisioned("profile = \"fcc\"", ""),
    BandState::Down(DownReason::Unreadable),
    BandState::Down(DownReason::Unreadable)
)]
fn the_golden_configurations_decide_the_bands(
    #[case] assessment: Assessment,
    #[case] mesh24: BandState,
    #[case] mesh5: BandState,
) {
    assert_eq!(assessment.band(Band::Mesh24), &mesh24);
    assert_eq!(assessment.band(Band::Mesh5), &mesh5);
}

/// Whether `json` reads as a `T`.
fn reads_as<T: DeserializeOwned>(json: Value) -> Result<(), String> {
    serde_json::from_value::<T>(json)
        .map(drop)
        .map_err(|e| e.to_string())
}

/// A golden file's body: whether a JSON value reads as it.
type Reads = fn(Value) -> Result<(), String>;

/// Every golden file with the body it reads as.
fn every_golden_file() -> Vec<(&'static str, Reads)> {
    let statuses = [
        golden::STATUS_FRESH_NODE,
        golden::STATUS_MOUNTING_UNSET,
        golden::STATUS_GROUND,
        golden::STATUS_CONFIG_UNREADABLE,
    ];
    let replies = [
        golden::APPLY_UAS,
        golden::APPLY_NEGATIVE_GAIN,
        golden::APPLY_PROFILE_NOT_SHIPPED,
        golden::APPLY_PASSPHRASE_MISSING,
    ];
    let states = [golden::STATE_FRESH_NODE, golden::STATE_PLAN];
    let with = |reads: Reads| move |file| (file, reads);
    statuses
        .map(with(reads_as::<Status>))
        .into_iter()
        .chain(replies.map(with(reads_as::<Assessment>)))
        .chain(states.map(with(reads_as::<State>)))
        .collect()
}

/// The JSON pointer of every object in `value`, `value` included.
fn objects(value: &Value, pointer: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            found.push(pointer.to_owned());
            for (key, member) in map {
                objects(member, &format!("{pointer}/{key}"), found);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                objects(item, &format!("{pointer}/{index}"), found);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// Every golden file `change`d at one object at a time, with the body it reads as.
fn changed_files(
    change: impl Fn(&serde_json::Map<String, Value>) -> Vec<(String, Value)>,
) -> Vec<(String, Value, Reads)> {
    let mut changed = Vec::new();
    for (file, reads) in every_golden_file() {
        let json: Value = serde_json::from_str(file).expect("JSON");
        assert_eq!(reads(json.clone()), Ok(()), "{file}");
        let mut pointers = Vec::new();
        objects(&json, "", &mut pointers);
        for pointer in pointers {
            let object = json
                .pointer(&pointer)
                .and_then(Value::as_object)
                .expect("an object");
            for (what, replacement) in change(object) {
                let mut body = json.clone();
                *body.pointer_mut(&pointer).expect("found") = replacement;
                changed.push((format!("the object at {pointer:?} {what}"), body, reads));
            }
        }
    }
    changed
}

#[test]
fn a_body_with_an_unknown_key_is_refused_at_every_level() {
    let changed = changed_files(|object| {
        let mut with_more = object.clone();
        with_more.insert("unknown".to_owned(), Value::Null);
        vec![("with an unknown key".to_owned(), Value::Object(with_more))]
    });
    for (what, body, reads) in changed {
        assert!(reads(body.clone()).is_err(), "{what} was read:\n{body:#}");
    }
}

#[test]
fn a_body_without_one_of_its_keys_is_refused() {
    let changed = changed_files(|object| {
        object
            .keys()
            .map(|key| {
                let mut without = object.clone();
                without.remove(key);
                (format!("without {key:?}"), Value::Object(without))
            })
            .collect()
    });
    for (what, body, reads) in changed {
        assert!(reads(body.clone()).is_err(), "{what} was read:\n{body:#}");
    }
}
