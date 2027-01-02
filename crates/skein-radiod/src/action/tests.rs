// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::collection::vec;
use proptest::prelude::*;
use skein_api::testing::reference_assessment;
use skein_common::radio::{Band, CoverageClass, TxLevel};
use skein_common::testing::assert_text_forms;
use skein_radio_core::testing::{self, GROUND, INTERFACE, IPV6_OFF, IPV6_ON, UAS, UNSET};
use skein_radio_core::{
    Command, Coverage, Desired, Input, Joined, MeshLink, MeshNolearn, Observation, Observed,
    RadioCore, Reading, Readings, UnitState, plan,
};

use super::*;

#[test]
fn a_band_with_actions_fails_at_its_first_with_no_port() {
    // Nothing read: each band's unit may run, so its first action is the stop (ADR-196 item 4).
    let plan = plan(
        &testing::desired(GROUND),
        &Observed::at_start(),
        testing::start(),
    );
    let failed = Err(ActionError::NoPort(BandActionKind::Stop));
    let run = run(&plan);
    assert_eq!((run[Band::Mesh24], run[Band::Mesh5]), (failed, failed));
}

#[test]
fn a_settled_band_is_done() {
    // Applied as desired, nothing read: mesh24 runs, and mesh5's unit, unread, may run, so it is
    // stopped (ADR-196 item 5).
    let desired = testing::desired(UAS);
    let run = run(&plan(
        &desired,
        &testing::applied(&desired),
        testing::start(),
    ));
    assert_eq!(
        (run[Band::Mesh24], run[Band::Mesh5]),
        (Ok(()), Err(ActionError::NoPort(BandActionKind::Stop)))
    );
}

#[test]
fn a_failed_action_is_reported_with_its_error_kinds_label() {
    assert_eq!(band_result(Ok(())), BandResult::Done);
    assert_eq!(
        band_result(Err(ActionError::NoPort(BandActionKind::CreateInterface))),
        BandResult::Failed {
            at: BandActionKind::CreateInterface,
            error: "no-port",
        }
    );
}

#[test]
fn every_action_error_kind_has_its_text_form() {
    assert_text_forms::<ActionErrorKind>(&["no-port"]);
}

/// A reading of `T` that is unread, or one of `known`.
fn reading<T: Clone + std::fmt::Debug + 'static>(
    known: Vec<T>,
) -> impl Strategy<Value = Reading<T>> {
    prop_oneof![
        Just(Reading::Unknown),
        proptest::sample::select(known).prop_map(Reading::Known),
    ]
}

/// A TX power reading: unread, or a whole dBm up to 30.
fn level() -> impl Strategy<Value = Reading<TxLevel>> {
    prop_oneof![
        Just(Reading::Unknown),
        (0_u8..=30).prop_map(|dbm| Reading::Known(TxLevel::from_dbm(dbm))),
    ]
}

/// A band's link: unread, none, one not joined, or one joined with its TX power and
/// `mesh_nolearn`, which the core reads on a joined link alone (#929).
fn link() -> impl Strategy<Value = Reading<MeshLink>> {
    prop_oneof![
        Just(Reading::Unknown),
        Just(Reading::Known(MeshLink::NoInterface)),
        Just(Reading::Known(MeshLink::NotJoined(INTERFACE))),
        (level(), reading(vec![MeshNolearn::On, MeshNolearn::Off])).prop_map(
            |(tx_power, nolearn)| Reading::Known(MeshLink::Joined(Joined {
                interface: INTERFACE,
                tx_power,
                nolearn,
            }))
        ),
    ]
}

/// A band's readings: each unread, or one of the values the core tells apart.
fn readings() -> impl Strategy<Value = Readings> {
    (
        link(),
        level(),
        reading(vec![testing::regdomain("IT"), testing::regdomain("US")]),
        reading(vec![
            UnitState::Inactive,
            UnitState::Failed,
            UnitState::Running,
        ]),
        prop_oneof![Just(Reading::Unknown), Just(IPV6_OFF), Just(IPV6_ON)],
        reading(vec![
            Coverage::Unsupported,
            Coverage::Unverified,
            Coverage::Class(CoverageClass::new(0)),
            Coverage::Class(CoverageClass::new(12)),
        ]),
    )
        .prop_map(
            |(link, card_max, regdomain, unit, ipv6, coverage)| Readings {
                link,
                card_max,
                regdomain,
                unit,
                ipv6,
                coverage,
            },
        )
}

/// A desired state: a fresh node's, or one of the core's test nodes'.
fn desired() -> impl Strategy<Value = Desired> {
    prop_oneof![
        Just(None),
        Just(Some(GROUND)),
        Just(Some(UAS)),
        Just(Some(UNSET)),
    ]
    .prop_map(|node| match node {
        Some(node_toml) => testing::desired(node_toml),
        None => Desired::from(&reference_assessment(None, None)),
    })
}

proptest! {
    /// Every plan the core makes, from any readings in any order, takes [`run`]'s results as its
    /// own report: no run of radiod's is refused, as a band fails only at an action it has. The
    /// observations are radiod's own, `Observation::new`'s with no TX level bound (ADR-226 item 7)
    /// and no adoption, which a bound would only count on.
    #[test]
    fn every_plan_the_core_makes_takes_its_runs_results(
        desired in desired(),
        observed in vec((readings(), readings()), 1..6),
        after in (readings(), readings()),
    ) {
        let now = testing::start();
        let (mut core, _observe) = RadioCore::start(desired, now);
        for (mesh24, mesh5) in observed {
            let observation = Observation::new(PerBand::new(mesh24, mesh5));
            let Some(Command::Run(plan)) = core.handle(Input::Observed(observation), now).into_command()
            else {
                continue;
            };
            let results = run(&plan).map(band_result);
            match plan.ran(results[Band::Mesh24], results[Band::Mesh5], PerBand::new(after.0, after.1)) {
                Ok(ran) => {
                    let _verified = core.handle(Input::Ran(ran), now);
                }
                Err(refused) => prop_assert!(false, "{refused}"),
            }
        }
    }
}
