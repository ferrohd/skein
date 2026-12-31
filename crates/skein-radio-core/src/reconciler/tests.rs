// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the core's steps: ADR-183's wake-ups, the periodic deadline, planning on readings and
//! verifying after a run, with a shell played by the tests.

use std::time::Duration;

use rstest::rstest;
use skein_common::config::DownReason;
use skein_common::regulatory::{Band, Mounting};
use skein_common::testing::secs;
use skein_common::tx_power::TxLevel;
use strum::VariantArray;

use super::*;
use crate::observed::Reading;
use crate::plan::{BandAction, BandActionKind};
use crate::ran::BandResult;
use crate::testing::{self, GROUND, PASSPHRASE, UAS, unread};

/// `t0` plus `offset`.
#[track_caller]
fn at(t0: Instant, offset: Duration) -> Instant {
    t0.checked_add(offset).expect("representable")
}

/// The step's command, which observes for `wake`.
#[track_caller]
fn observes(step: &Step, wake: Wake) {
    assert_eq!(step.outcome(), &Outcome::Observe(wake));
    assert!(
        matches!(step.command(), Some(Command::Observe(asked)) if *asked == wake),
        "{step:?}"
    );
}

/// The plan of the step's command, a run.
#[track_caller]
fn run_of(step: Step) -> Plan {
    match step.into_command() {
        Some(Command::Run(plan)) => plan,
        other => panic!("a run: {other:?}"),
    }
}

/// A core of `node_toml` at `t0` that has observed, planned, run and verified once.
fn converged(node_toml: &str, t0: Instant) -> RadioCore {
    let (mut core, step) = RadioCore::start(testing::desired(node_toml), t0);
    observes(&step, Wake::Start);
    let plan = run_of(core.handle(Input::Observed(unread()), t0));
    let step = core.handle(Input::Ran(testing::ran_all(plan)), t0);
    assert!(matches!(step.outcome(), Outcome::Converged(_)), "{step:?}");
    core
}

/// The failure of a band's `action`, as the shell reports it.
const fn failed(action: BandActionKind) -> BandResult {
    BandResult::Failed {
        at: action,
        error: "wpa-supplicant-failed",
    }
}

#[test]
fn at_start_the_core_asks_for_a_full_observe_and_sets_the_periodic_deadline() {
    let t0 = testing::start();
    let (core, step) = RadioCore::start(testing::desired(GROUND), t0);
    observes(&step, Wake::Start);
    assert_eq!(Wake::Start.scope(), Scope::Full);
    assert_eq!(core.next_deadline(), Some(at(t0, secs(60.0))));
}

#[test]
fn every_event_makes_the_core_observe_again_and_keeps_the_deadline() {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    for &source in EventSource::VARIANTS {
        let step = core.handle(Input::Event(source), at(t0, secs(30.0)));
        observes(&step, Wake::Event(source));
        assert_eq!(Wake::Event(source).scope(), Scope::Again);
        assert_eq!(core.next_deadline(), Some(at(t0, secs(60.0))), "{source}");
    }
}

#[test]
fn every_loss_makes_the_core_observe_everything_and_moves_the_deadline() {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    for &loss in Loss::VARIANTS {
        let step = core.handle(Input::Lost(loss), at(t0, secs(30.0)));
        observes(&step, Wake::Lost(loss));
        assert_eq!(Wake::Lost(loss).scope(), Scope::Full);
        assert_eq!(core.next_deadline(), Some(at(t0, secs(90.0))), "{loss}");
    }
}

#[rstest]
#[case::early(59.0, None, 60.0)]
#[case::due(60.0, Some(Wake::Periodic), 120.0)]
#[case::late(90.0, Some(Wake::Periodic), 150.0)]
fn the_deadline_brings_the_periodic_full_observe_only_once_it_is_due(
    #[case] after: f64,
    #[case] wake: Option<Wake>,
    #[case] next: f64,
) {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    let step = core.handle(Input::Deadline, at(t0, secs(after)));
    if let Some(wake) = wake {
        observes(&step, wake);
    } else {
        assert_eq!(step.outcome(), &Outcome::NotDue);
        assert!(step.command().is_none(), "{step:?}");
    }
    assert_eq!(core.next_deadline(), Some(at(t0, secs(next))));
}

#[test]
fn a_new_desired_state_makes_the_core_observe_again_and_plan_from_it() {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    let step = core.handle(Input::Desired(Box::new(testing::desired(UAS))), t0);
    observes(&step, Wake::DesiredChanged);
    let step = core.handle(Input::Observed(unread()), t0);
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Mesh5));
    assert_eq!(
        run_of(step).to_string(),
        "mesh24: nothing to do: runs\nmesh5: stop: verdict-down (mounting-forbids-band)\n"
    );
}

#[test]
fn readings_that_leave_nothing_to_do_give_each_bands_reason_and_no_command() {
    let t0 = testing::start();
    let mut core = converged(UAS, t0);
    let step = core.handle(Input::Event(EventSource::Rtnetlink), t0);
    observes(&step, Wake::Event(EventSource::Rtnetlink));
    let step = core.handle(Input::Observed(unread()), t0);
    assert_eq!(
        step.outcome(),
        &Outcome::NothingToDo(PerBand::new(
            Settled::Runs,
            Settled::Down(DownReason::MountingForbids(Mounting::Uas))
        ))
    );
    assert!(step.command().is_none(), "{step:?}");
}

#[test]
fn a_run_is_recorded_and_verified_without_running_again() {
    let t0 = testing::start();
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let step = core.handle(Input::Observed(unread()), t0);
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Both));
    let step = core.handle(Input::Ran(testing::ran_all(run_of(step))), t0);
    assert_eq!(
        step.outcome(),
        &Outcome::Converged(PerBand::new(Settled::Runs, Settled::Runs))
    );
    assert!(step.command().is_none(), "{step:?}");
    let status = core.status();
    for (band, level) in [(Band::Mesh24, 15), (Band::Mesh5, 22)] {
        let band = &status.bands[band];
        assert_eq!(
            band.applied,
            Applied::Started {
                plan: (),
                tx_power: Some(TxLevel::from_dbm(level))
            }
        );
        assert_eq!(
            band.steps,
            Some(BandSteps::Settled(Settled::Runs)),
            "{band:?}"
        );
        assert_eq!(band.failure, None);
    }
}

#[test]
fn a_failed_action_leaves_only_its_band_to_the_next_wake_up() {
    let t0 = testing::start();
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let plan = run_of(core.handle(Input::Observed(unread()), t0));
    // mesh24's start fails after its interface was created and its TX power set; mesh5 runs all.
    assert_eq!(
        plan.mesh24().actions().last().map(BandAction::kind),
        Some(BandActionKind::Start)
    );
    let ran = testing::ran(plan, failed(BandActionKind::Start), BandResult::Done);
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(step.outcome(), &Outcome::Unconverged(Bands::Mesh24));
    assert!(step.command().is_none(), "verifying runs nothing: {step:?}");
    let status = core.status();
    assert_eq!(
        status.bands[Band::Mesh24].failure,
        Some(Failure {
            action: BandActionKind::Start,
            error: "wpa-supplicant-failed"
        })
    );
    assert_eq!(
        status.bands[Band::Mesh24].applied,
        Applied::InterfaceCreated
    );
    assert_eq!(status.bands[Band::Mesh5].failure, None);

    // The next wake-up plans the failed band again on the interface radiod created, and leaves
    // the other alone (B16).
    let later = at(t0, secs(5.0));
    let step = core.handle(Input::Event(EventSource::WpaSupplicant), later);
    observes(&step, Wake::Event(EventSource::WpaSupplicant));
    let step = core.handle(Input::Observed(unread()), later);
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Mesh24));
    assert_eq!(
        run_of(step).to_string(),
        "mesh24: set-tx-power 15 dBm: before-start\nmesh24: start: not-started\nmesh5: nothing to do: runs\n"
    );
}

/// What wakes the core after a failed run, in the retry test.
#[derive(Debug, Clone, Copy)]
enum NextWakeUp {
    /// A `wpa_supplicant` event, at the instant of the failure.
    Event,
    /// A lost control socket, at the instant of the failure.
    Loss,
    /// No event: the periodic deadline, when it is due.
    PeriodicDeadline,
}

/// `plan` run with `mesh24`'s last action, its start, failing, and every `mesh5` action done.
#[track_caller]
fn ran_with_mesh24_failing(plan: Plan) -> Ran {
    assert_eq!(
        plan.mesh24().actions().last().map(BandAction::kind),
        Some(BandActionKind::Start),
        "{plan}"
    );
    testing::ran(plan, failed(BandActionKind::Start), BandResult::Done)
}

/// ADR-189: no backoff. The same failure, three times over, is planned again by the very next
/// wake-up, at the instant of the failure for an event or a loss, and by the periodic deadline
/// within [`PERIODIC_OBSERVE`] without one; the plan is the same each time.
#[rstest]
#[case::an_event(NextWakeUp::Event)]
#[case::a_loss(NextWakeUp::Loss)]
#[case::the_periodic_observe(NextWakeUp::PeriodicDeadline)]
fn a_failed_band_is_planned_again_at_the_next_wake_up_with_no_backoff(#[case] next: NextWakeUp) {
    let t0 = testing::start();
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let mut plan = run_of(core.handle(Input::Observed(unread()), t0));
    let mut now = t0;
    for attempt in 1..=3 {
        let step = core.handle(Input::Ran(ran_with_mesh24_failing(plan)), now);
        assert_eq!(
            step.outcome(),
            &Outcome::Unconverged(Bands::Mesh24),
            "attempt {attempt}"
        );
        assert!(step.command().is_none(), "attempt {attempt}: {step:?}");
        let due = core.next_deadline().expect("a periodic deadline");
        assert!(due <= at(now, PERIODIC_OBSERVE), "attempt {attempt}");
        let (input, wake) = match next {
            NextWakeUp::Event => (
                Input::Event(EventSource::WpaSupplicant),
                Wake::Event(EventSource::WpaSupplicant),
            ),
            NextWakeUp::Loss => (
                Input::Lost(Loss::WpaSupplicantLost),
                Wake::Lost(Loss::WpaSupplicantLost),
            ),
            NextWakeUp::PeriodicDeadline => {
                now = due;
                (Input::Deadline, Wake::Periodic)
            }
        };
        observes(&core.handle(input, now), wake);
        let step = core.handle(Input::Observed(unread()), now);
        assert_eq!(
            step.outcome(),
            &Outcome::Planned(Bands::Mesh24),
            "attempt {attempt}"
        );
        plan = run_of(step);
        assert_eq!(
            plan.to_string(),
            "mesh24: set-tx-power 15 dBm: before-start\nmesh24: start: not-started\nmesh5: nothing to do: runs\n",
            "attempt {attempt}"
        );
    }
}

#[test]
fn the_status_shows_each_bands_verdict_and_tx_power_and_never_the_passphrase() {
    let t0 = testing::start();
    let mut core = converged(UAS, t0);
    let readings = Readings {
        card_max: Reading::Known(TxLevel::from_dbm(12)),
        ..Readings::UNKNOWN
    };
    let step = core.handle(Input::Lost(Loss::DriverReload), t0);
    observes(&step, Wake::Lost(Loss::DriverReload));
    let plan = run_of(core.handle(Input::Observed(PerBand::new(readings, readings)), t0));
    assert_eq!(
        plan.to_string(),
        "mesh24: set-tx-power 12 dBm: recorded-differs (15 dBm)\n\
         mesh5: nothing to do: down (mounting-forbids-band)\n"
    );
    let status = core.status();
    let mesh24 = &status.bands[Band::Mesh24];
    let BandVerdict::Run(power) = mesh24.verdict else {
        panic!("mesh24 runs: {:?}", mesh24.verdict)
    };
    assert_eq!(
        power.map(|power| power.level()),
        Some(TxLevel::from_dbm(12))
    );
    assert_eq!(mesh24.readings, readings);
    let mesh5 = &status.bands[Band::Mesh5];
    assert_eq!(mesh5.verdict.kind(), "mounting-forbids-band");
    let shown = format!("{status:?}{status:#?}{core:?}");
    let secret = std::str::from_utf8(PASSPHRASE).expect("ASCII").trim_end();
    assert!(!shown.contains(secret), "{shown}");
}

#[test]
fn before_its_first_plan_the_status_has_no_steps() {
    let (core, _) = RadioCore::start(testing::desired(GROUND), testing::start());
    for (_, band) in core.status().bands.iter() {
        assert_eq!(band.steps, None);
        assert_eq!(band.applied, Applied::Stopped);
    }
}

/// ADR-193: the TX power is set before the start, and the shell runs none of a band's actions
/// after one that fails, so a band whose TX power cannot be set is not started, and the next
/// wake-up tries both again, on the interface radiod created (ADR-196).
#[test]
fn a_band_whose_tx_power_fails_before_its_start_is_not_started() {
    let t0 = testing::start();
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let plan = run_of(core.handle(Input::Observed(unread()), t0));
    let ran = testing::ran(plan, failed(BandActionKind::SetTxPower), BandResult::Done);
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(step.outcome(), &Outcome::Unconverged(Bands::Mesh24));
    let mesh24 = &core.status().bands[Band::Mesh24];
    assert_eq!(mesh24.applied, Applied::InterfaceCreated, "not started");
    assert_eq!(
        mesh24.failure.map(|failure| failure.action),
        Some(BandActionKind::SetTxPower)
    );

    observes(
        &core.handle(Input::Event(EventSource::Nl80211), t0),
        Wake::Event(EventSource::Nl80211),
    );
    let step = core.handle(Input::Observed(unread()), t0);
    assert_eq!(
        run_of(step).to_string(),
        "mesh24: set-tx-power 15 dBm: before-start\n\
         mesh24: start: not-started\n\
         mesh5: nothing to do: runs\n"
    );
}

/// A `SetTxPower` that failed on a running band is not recorded as set: the record keeps the
/// level radiod did set, so the next wake-up sets the formula's again, rather than trust a level
/// that never reached the driver (before the join no read-back is compared, ADR-193 item 1).
#[test]
fn a_failed_set_tx_power_on_a_running_band_is_not_recorded_and_the_next_wake_up_sets_it() {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    let card = Readings {
        card_max: Reading::Known(TxLevel::from_dbm(12)),
        ..Readings::UNKNOWN
    };
    let read = PerBand::new(card, Readings::UNKNOWN);
    let expected = "mesh24: set-tx-power 12 dBm: recorded-differs (15 dBm)\n\
                    mesh5: nothing to do: runs\n";
    observes(
        &core.handle(Input::Event(EventSource::Nl80211), t0),
        Wake::Event(EventSource::Nl80211),
    );
    let plan = run_of(core.handle(Input::Observed(read), t0));
    assert_eq!(plan.to_string(), expected);
    let ran = plan
        .ran(failed(BandActionKind::SetTxPower), BandResult::Done, read)
        .expect("the plan's own action");
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(step.outcome(), &Outcome::Unconverged(Bands::Mesh24));
    assert_eq!(
        core.status().bands[Band::Mesh24].applied,
        Applied::Started {
            plan: (),
            tx_power: Some(TxLevel::from_dbm(15))
        },
        "the level radiod set, not the one that failed"
    );

    observes(
        &core.handle(Input::Event(EventSource::Nl80211), t0),
        Wake::Event(EventSource::Nl80211),
    );
    let step = core.handle(Input::Observed(read), t0);
    assert_eq!(run_of(step).to_string(), expected);
}

#[rstest]
// A band with nothing to do has no action to fail.
#[case::a_failure_of_a_settled_band(
    UAS,
    BandResult::Done,
    failed(BandActionKind::Start),
    (Band::Mesh5, BandActionKind::Start)
)]
// With no regdomain read, a fresh node's plan sets none.
#[case::a_failure_of_an_action_the_band_does_not_have(
    GROUND,
    failed(BandActionKind::SetRegdomain),
    BandResult::Done,
    (Band::Mesh24, BandActionKind::SetRegdomain)
)]
fn a_report_of_a_failed_action_the_plan_does_not_have_is_refused(
    #[case] node_toml: &str,
    #[case] mesh24: BandResult,
    #[case] mesh5: BandResult,
    #[case] refused: (Band, BandActionKind),
) {
    let plan = plan::plan(
        &testing::desired(node_toml),
        &Observed::at_start(),
        testing::start(),
    );
    let error = plan
        .ran(mesh24, mesh5, unread())
        .expect_err("no such action");
    assert_eq!((error.band(), error.action()), refused);
    assert_eq!(error.kind(), "no-such-action");
}
