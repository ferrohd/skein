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
use crate::plan::BandActionKind;
use crate::testing::{self, GROUND, PASSPHRASE, UAS};

/// The shell read nothing.
fn unknown() -> PerBand<Readings> {
    PerBand::new(Readings::UNKNOWN, Readings::UNKNOWN)
}

/// `t0` plus `offset`.
#[track_caller]
fn at(t0: Instant, offset: Duration) -> Instant {
    t0.checked_add(offset).expect("representable")
}

/// The step's one command, which observes for `wake`.
#[track_caller]
fn observes(step: &Step, wake: Wake) {
    assert_eq!(step.outcome, Outcome::Observe(wake));
    assert!(
        matches!(step.commands.as_slice(), [Command::Observe(asked)] if *asked == wake),
        "{step:?}"
    );
}

/// The plan of the step's one command, a run.
#[track_caller]
fn run_of(step: Step) -> Plan {
    match <[Command; 1]>::try_from(step.commands) {
        Ok([Command::Run(plan)]) => plan,
        other => panic!("one run: {other:?}"),
    }
}

/// The shell ran every action of `plan`, and read nothing.
fn ran_all(plan: Plan) -> Ran {
    let (mesh24, mesh5) = plan.into_bands();
    Ran {
        mesh24: BandRan {
            done: mesh24.into_actions(),
            failure: None,
        },
        mesh5: BandRan {
            done: mesh5.into_actions(),
            failure: None,
        },
        readings: unknown(),
    }
}

/// A core of `node_toml` at `t0` that has observed, planned, run and verified once.
fn converged(node_toml: &str, t0: Instant) -> RadioCore {
    let (mut core, step) = RadioCore::start(testing::desired(node_toml), t0);
    observes(&step, Wake::Start);
    let plan = run_of(core.handle(Input::Observed(unknown()), t0));
    let step = core.handle(Input::Ran(ran_all(plan)), t0);
    assert!(matches!(step.outcome, Outcome::Converged(_)), "{step:?}");
    core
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
        assert_eq!(step.outcome, Outcome::NotDue);
        assert!(step.commands.is_empty(), "{step:?}");
    }
    assert_eq!(core.next_deadline(), Some(at(t0, secs(next))));
}

#[test]
fn a_new_desired_state_makes_the_core_observe_again_and_plan_from_it() {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    let step = core.handle(Input::Desired(Box::new(testing::desired(UAS))), t0);
    observes(&step, Wake::DesiredChanged);
    let step = core.handle(Input::Observed(unknown()), t0);
    assert_eq!(step.outcome, Outcome::Planned(NonEmpty::new(Band::Mesh5)));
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
    let step = core.handle(Input::Observed(unknown()), t0);
    assert_eq!(
        step.outcome,
        Outcome::NothingToDo(PerBand::new(
            Settled::Runs,
            Settled::Down(DownReason::MountingForbids(Mounting::Uas))
        ))
    );
    assert!(step.commands.is_empty(), "{step:?}");
}

#[test]
fn a_run_is_recorded_and_verified_without_running_again() {
    let t0 = testing::start();
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let step = core.handle(Input::Observed(unknown()), t0);
    let mut both = NonEmpty::new(Band::Mesh24);
    both.push(Band::Mesh5);
    assert_eq!(step.outcome, Outcome::Planned(both));
    let step = core.handle(Input::Ran(ran_all(run_of(step))), t0);
    assert_eq!(
        step.outcome,
        Outcome::Converged(PerBand::new(Settled::Runs, Settled::Runs))
    );
    assert!(step.commands.is_empty(), "{step:?}");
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
    let (mesh24, mesh5) = run_of(core.handle(Input::Observed(unknown()), t0)).into_bands();
    let failure = Failure {
        action: BandActionKind::Start,
        error: "wpa-supplicant-failed",
    };
    // mesh24's start fails, so its TX power is not set; mesh5 runs all.
    assert_eq!(mesh24.actions()[0].kind(), BandActionKind::Start);
    let ran = Ran {
        mesh24: BandRan {
            done: Vec::new(),
            failure: Some(failure),
        },
        mesh5: BandRan {
            done: mesh5.into_actions(),
            failure: None,
        },
        readings: unknown(),
    };
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(
        step.outcome,
        Outcome::Unconverged(NonEmpty::new(Band::Mesh24))
    );
    assert!(step.commands.is_empty(), "verifying runs nothing: {step:?}");
    let status = core.status();
    assert_eq!(status.bands[Band::Mesh24].failure, Some(failure));
    assert_eq!(status.bands[Band::Mesh24].applied, Applied::Stopped);
    assert_eq!(status.bands[Band::Mesh5].failure, None);

    // The next wake-up plans the failed band again, and leaves the other alone (B16).
    let later = at(t0, secs(5.0));
    let step = core.handle(Input::Event(EventSource::WpaSupplicant), later);
    observes(&step, Wake::Event(EventSource::WpaSupplicant));
    let step = core.handle(Input::Observed(unknown()), later);
    assert_eq!(step.outcome, Outcome::Planned(NonEmpty::new(Band::Mesh24)));
    assert_eq!(
        run_of(step).to_string(),
        "mesh24: start: not-started\nmesh24: set-tx-power 15 dBm: started\nmesh5: nothing to do: runs\n"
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

/// `plan` run with `mesh24`'s first action, its start, failing, and every `mesh5` action done.
#[track_caller]
fn ran_with_mesh24_failing(plan: Plan) -> Ran {
    let (mesh24, mesh5) = plan.into_bands();
    assert_eq!(
        mesh24.actions().first().map(BandAction::kind),
        Some(BandActionKind::Start),
        "{:?}",
        mesh24.without_plan()
    );
    Ran {
        mesh24: BandRan {
            done: Vec::new(),
            failure: Some(Failure {
                action: BandActionKind::Start,
                error: "wpa-supplicant-failed",
            }),
        },
        mesh5: BandRan {
            done: mesh5.into_actions(),
            failure: None,
        },
        readings: unknown(),
    }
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
    let mut plan = run_of(core.handle(Input::Observed(unknown()), t0));
    let mut now = t0;
    for attempt in 1..=3 {
        let step = core.handle(Input::Ran(ran_with_mesh24_failing(plan)), now);
        assert_eq!(
            step.outcome,
            Outcome::Unconverged(NonEmpty::new(Band::Mesh24)),
            "attempt {attempt}"
        );
        assert!(step.commands.is_empty(), "attempt {attempt}: {step:?}");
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
        let step = core.handle(Input::Observed(unknown()), now);
        assert_eq!(
            step.outcome,
            Outcome::Planned(NonEmpty::new(Band::Mesh24)),
            "attempt {attempt}"
        );
        plan = run_of(step);
        assert_eq!(
            plan.to_string(),
            "mesh24: start: not-started\nmesh24: set-tx-power 15 dBm: started\nmesh5: nothing to do: runs\n",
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
    assert_eq!(mesh24.verdict.kind(), "run");
    assert_eq!(
        mesh24.tx_power.map(|power| power.level()),
        Some(TxLevel::from_dbm(12))
    );
    assert_eq!(mesh24.readings, readings);
    let mesh5 = &status.bands[Band::Mesh5];
    assert_eq!(mesh5.verdict.kind(), "mounting-forbids-band");
    assert_eq!(mesh5.tx_power, None);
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
