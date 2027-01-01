// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! radiod's golden JSON (`skein_api::fixtures::radiod`), written as a server does and read as a
//! client does, through the crate's public API alone: each file is its body's value, both ways,
//! and a body with a key missing or one more is refused, at every level. `/state`'s plans come
//! from a run of skein-radio-core, as radiod's shell drives it.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::fmt::Debug;
use std::io;
use std::path::PathBuf;
use std::time::Instant;

use rstest::rstest;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use skein_api::fixtures::radiod as golden;
use skein_api::radiod::{Assessment, BandState, ConfigProblem, LastPlan, Revision, State, Status};
use skein_api::testing::{PASSPHRASE, down, not_provisioned, reference_assessment, reference_node};
use skein_common::radio::{Band, CoverageClass, PerBand};
use skein_config::{self as config, ConfigError, DownReasonKind, MissingItemKind};
use skein_radio_core::testing::{self, IPV6_OFF, link_and_unit, regdomain};
use skein_radio_core::{
    BandResult, Command, Coverage, Desired, EventSource, Input, MeshLink, MeshNolearn, RadioCore,
    Reading, Readings, Step, UnitState,
};
use skein_settings::{NODE_PATH, SettingsError};
use strum::VariantArray;

/// A provisioned reference node's `node.toml`, `node` added to its `[node]` table and `extra`
/// after it.
fn provisioned_toml(node: &str, extra: &str) -> String {
    format!("[node]\nid = 7\n{node}\n[mesh]\nname = \"alpha\"\n{extra}")
}

/// A provisioned reference node, `node` added to its `[node]` table and `extra` after it.
fn provisioned(node: &str, extra: &str) -> Assessment {
    reference_node(Some(&provisioned_toml(node, extra)), Some(PASSPHRASE))
}

fn fresh_node() -> Assessment {
    reference_node(None, None)
}

/// A reference node whose `node.toml` has its node ID and mesh name, with no passphrase file yet.
fn passphrase_missing() -> Assessment {
    reference_node(Some("[node]\nid = 7\n[mesh]\nname = \"alpha\"\n"), None)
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
        error: ConfigProblem::from(&ConfigError::Settings(SettingsError::Io {
            path: PathBuf::from(NODE_PATH),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        })),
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

/// The readings of a band whose interface the shell read `link` and its unit `unit`, and nothing
/// else.
const fn read(link: MeshLink, unit: UnitState) -> Readings {
    link_and_unit(Reading::Known(link), Reading::Known(unit))
}

/// radiod's core for a node with `assessment`, driven as radiod's shell drives it: started at
/// `t0`, then handed what the shell read of each band at its first observe. The step that plans
/// from them.
fn first_plan(
    assessment: &config::Assessment,
    readings: PerBand<Readings>,
    t0: Instant,
) -> (RadioCore, Step) {
    let (mut core, _observe) = RadioCore::start(Desired::from(assessment), t0);
    let step = core.handle(Input::Observed(readings.into()), t0);
    (core, step)
}

/// `/state` of a node with `assessment`, its `node.toml` at `revision`, after its core's `step`:
/// the plan as radiod's shell writes it, from the step's outcome and the core's status.
fn state(
    revision: Option<Revision>,
    assessment: &config::Assessment,
    core: &RadioCore,
    step: &Step,
) -> State {
    State {
        revision,
        desired: Assessment::from(assessment),
        plan: LastPlan::try_from((step.outcome(), &core.status())).expect("the core's plan"),
    }
}

/// A fresh node's first plan: both bands down, their units inactive and no interface.
fn fresh_node_state() -> State {
    let assessment = reference_assessment(None, None);
    let fresh = read(MeshLink::NoInterface, UnitState::Inactive);
    let (core, step) = first_plan(&assessment, PerBand::new(fresh, fresh), testing::start());
    state(None, &assessment, &core, &step)
}

/// The `ground` node's `node.toml`.
fn ground_toml() -> String {
    provisioned_toml("mounting = \"ground\"", "")
}

/// The revision of the `ground` node's `node.toml`, as the validator takes it.
fn ground_revision() -> Revision {
    Revision::from(config::Revision::of(ground_toml().as_bytes()))
}

/// The coverage class a card reads before radiod sets the node's (the kernel's default).
const DEFAULT_COVERAGE: Reading<Coverage> = Reading::Known(Coverage::Class(CoverageClass::new(0)));

/// The `ground` node's first plan at `t0`, and its core: `mesh24`'s unit runs with no interface
/// and its radio reports `US`, `mesh5`'s unit is inactive with no interface, and both cards are at
/// the default coverage class.
fn ground_first_plan(t0: Instant) -> (config::Assessment, RadioCore, Step) {
    let assessment = reference_assessment(Some(&ground_toml()), Some(PASSPHRASE));
    let mesh24 = Readings {
        regdomain: Reading::Known(regdomain("US")),
        coverage: DEFAULT_COVERAGE,
        ..read(MeshLink::NoInterface, UnitState::Running)
    };
    let mesh5 = Readings {
        coverage: DEFAULT_COVERAGE,
        ..read(MeshLink::NoInterface, UnitState::Inactive)
    };
    let (core, step) = first_plan(&assessment, PerBand::new(mesh24, mesh5), t0);
    (assessment, core, step)
}

/// The `ground` node's first plan.
fn ground_plan_state() -> State {
    let (assessment, core, step) = ground_first_plan(testing::start());
    state(Some(ground_revision()), &assessment, &core, &step)
}

/// What the shell reads of a band of the `ground` node once radiod has created its interface:
/// `link`, `unit`, IPv6 off on it and the node's coverage class on its card, 12 for the 5000 m of
/// `mesh24`, the longer distance (04 §4.2).
const fn applied(link: MeshLink, unit: UnitState) -> Readings {
    Readings {
        ipv6: IPV6_OFF,
        coverage: Reading::Known(Coverage::Class(CoverageClass::new(12))),
        ..read(link, unit)
    }
}

/// The `ground` node at `t0` once its first plan ran, every action done, and the shell read IPv6
/// off on each new interface: the step of that run's verification, and the core.
fn ground_after_the_first_run(t0: Instant) -> (config::Assessment, RadioCore, Step) {
    let (assessment, mut core, step) = ground_first_plan(t0);
    let Some(Command::Run(plan)) = step.into_command() else {
        panic!("the first plan runs")
    };
    let ran = plan
        .ran(BandResult::Done, BandResult::Done, interfaces_ready())
        .expect("each band's own actions");
    let step = core.handle(Input::Ran(ran), t0);
    (assessment, core, step)
}

/// Each band's new interface, not joined, its unit inactive, as [`applied`] has it.
const fn interfaces_ready() -> PerBand<Readings> {
    let ready = applied(MeshLink::NotJoined(testing::INTERFACE), UnitState::Inactive);
    PerBand::new(ready, ready)
}

/// The `ground` node after its first plan ran: each band starts now, IPv6 read off on its new
/// interface (ADR-180 item 9).
fn ground_unconverged_state() -> State {
    let (assessment, core, step) = ground_after_the_first_run(testing::start());
    state(Some(ground_revision()), &assessment, &core, &step)
}

/// The `ground` node after the plan that started its bands ran, every action done: `mesh24`
/// joined, its unit running and its `mesh_nolearn` read off; `mesh5`'s unit failed.
fn ground_joined_state() -> State {
    let t0 = testing::start();
    let (assessment, mut core, _) = ground_after_the_first_run(t0);
    let _observe = core.handle(Input::Event(EventSource::Rtnetlink), t0);
    let Some(Command::Run(plan)) = core
        .handle(Input::Observed(interfaces_ready().into()), t0)
        .into_command()
    else {
        panic!("the starts run")
    };
    let after = PerBand::new(
        Readings {
            link: testing::joined(Reading::Unknown, Reading::Known(MeshNolearn::Off)),
            ..applied(testing::JOINED_LINK, UnitState::Running)
        },
        applied(MeshLink::NotJoined(testing::INTERFACE), UnitState::Failed),
    );
    let ran = plan
        .ran(BandResult::Done, BandResult::Done, after)
        .expect("each band's own actions");
    let step = core.handle(Input::Ran(ran), t0);
    state(Some(ground_revision()), &assessment, &core, &step)
}

#[rstest]
#[case::a_fresh_node(fresh_node_state(), golden::STATE_FRESH_NODE)]
#[case::a_first_plan(ground_plan_state(), golden::STATE_PLAN)]
#[case::a_run_that_left_the_starts_to_the_next_trigger(
    ground_unconverged_state(),
    golden::STATE_UNCONVERGED
)]
#[case::a_run_that_started_the_bands(ground_joined_state(), golden::STATE_JOINED)]
fn a_state_is_its_golden_file(#[case] state: State, #[case] file: &str) {
    assert_golden(&state, file);
}

/// Each golden `/state` of the `ground` node carries the revision radiod gives that node's
/// `node.toml`, as skein-config's `Revision::of` takes it (ADR-182 item 4).
#[rstest]
#[case::a_first_plan(golden::STATE_PLAN)]
#[case::a_run_that_left_the_starts_to_the_next_trigger(golden::STATE_UNCONVERGED)]
#[case::a_run_that_started_the_bands(golden::STATE_JOINED)]
fn the_goldens_revision_is_the_validators_of_its_node_toml(#[case] file: &str) {
    let state: State = serde_json::from_str(file).expect("a golden state");
    assert_eq!(state.revision, Some(ground_revision()));
}

/// What the configurations of the golden files let each band do, so a file made from the wrong
/// configuration fails here as well as against its file.
#[rstest]
#[case::a_fresh_node_lacks_every_item(
    fresh_node(),
    not_provisioned(MissingItemKind::VARIANTS),
    not_provisioned(MissingItemKind::VARIANTS)
)]
#[case::a_draft_before_the_passphrase_lacks_it(
    passphrase_missing(),
    not_provisioned(&[MissingItemKind::Passphrase]),
    not_provisioned(&[MissingItemKind::Passphrase])
)]
#[case::the_mounting_unset_keeps_mesh5_down(
    provisioned("", ""),
    BandState::Run,
    down(DownReasonKind::MountingUnset)
)]
#[case::uas_forbids_mesh5(
    provisioned("mounting = \"uas\"", ""),
    BandState::Run,
    down(DownReasonKind::MountingForbids)
)]
#[case::a_negative_gain_takes_its_band_down_alone(
    provisioned("mounting = \"ground\"", "[radio.mesh24]\nantenna_gain_dbi = -1.0\n"),
    down(DownReasonKind::Antenna),
    BandState::Run
)]
#[case::a_profile_not_shipped_keeps_both_down(
    provisioned("profile = \"fcc\"", ""),
    down(DownReasonKind::Unreadable),
    down(DownReasonKind::Unreadable)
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
    let states = [
        golden::STATE_FRESH_NODE,
        golden::STATE_PLAN,
        golden::STATE_UNCONVERGED,
        golden::STATE_JOINED,
    ];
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
