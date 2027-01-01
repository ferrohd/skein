// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the core's steps: ADR-183's wake-ups, the periodic deadline, planning on readings and
//! verifying after a run, with a shell played by the tests.

use std::time::Duration;

use rstest::rstest;
use skein_common::radio::{Band, Mounting, TxLevel};
use skein_common::testing::secs;
use skein_config::{DownReason, DownReasonKind, VerdictKind};
use strum::VariantArray;

use super::*;
use crate::observed::{
    Adopted, Adoption, KnownLevel, MeshLink, MeshNolearn, Observation, Reading, StartedLevel,
    UnitState,
};
use crate::plan::{BandAction, BandActionKind};
use crate::ran::BandResult;
use crate::testing::{
    self, FRESH, GROUND, IPV6_OFF, JOINED, OTHER_PASSPHRASE, PASSPHRASE, UAS, fresh, joined_at,
    unread,
};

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

/// A core of `node_toml` at `t0` that has observed, planned, run and verified twice: its first
/// plan, each band read [`FRESH`], gives each band that runs a new interface with IPv6 off, and
/// the next trigger, IPv6 read off, starts it (ADR-180 item 9).
fn converged(node_toml: &str, t0: Instant) -> RadioCore {
    let desired = testing::desired(node_toml);
    let after = units_as_desired(&desired);
    let (mut core, step) = RadioCore::start(desired, t0);
    observes(&step, Wake::Start);
    let plan = run_of(core.handle(Input::Observed(fresh().into()), t0));
    let ran = plan
        .ran(BandResult::Done, BandResult::Done, ipv6_read_off())
        .expect("every action done");
    let step = core.handle(Input::Ran(ran), t0);
    assert!(
        matches!(step.outcome(), Outcome::Unconverged(_)),
        "{step:?}"
    );
    let source = EventSource::Rtnetlink;
    observes(&core.handle(Input::Event(source), t0), Wake::Event(source));
    let plan = run_of(core.handle(Input::Observed(ipv6_read_off().into()), t0));
    let ran = plan
        .ran(BandResult::Done, BandResult::Done, after)
        .expect("every action done");
    let step = core.handle(Input::Ran(ran), t0);
    assert!(matches!(step.outcome(), Outcome::Converged(_)), "{step:?}");
    core
}

/// What the shell reads of each band once `desired` is applied, nothing else read: its link
/// joined, its unit running and IPv6 off where the band runs, its unit inactive where it is down.
fn units_as_desired(desired: &Desired) -> PerBand<Readings> {
    fn unit<P>(verdict: &BandVerdict<P>) -> Readings {
        match verdict {
            BandVerdict::Run(_) => Readings {
                unit: Reading::Known(UnitState::Running),
                ipv6: IPV6_OFF,
                ..JOINED
            },
            BandVerdict::Down(_) => Readings {
                unit: Reading::Known(UnitState::Inactive),
                ..Readings::UNKNOWN
            },
        }
    }
    PerBand::new(unit(desired.mesh24()), unit(desired.mesh5()))
}

/// Each band's new interface, IPv6 read off on it, nothing else read.
const fn ipv6_read_off() -> PerBand<Readings> {
    PerBand::new(testing::READY_TO_START, testing::READY_TO_START)
}

/// A core of `GROUND` at `t0` whose first plan, each band read [`FRESH`], gave each band a new
/// interface with IPv6 off, and the step of its next observe, IPv6 read off, which starts each
/// band (ADR-180 item 9).
fn ready_to_start(t0: Instant) -> (RadioCore, Step) {
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let plan = run_of(core.handle(Input::Observed(fresh().into()), t0));
    let ran = plan
        .ran(BandResult::Done, BandResult::Done, ipv6_read_off())
        .expect("every action done");
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(step.outcome(), &Outcome::Unconverged(Bands::Both));
    let source = EventSource::Rtnetlink;
    observes(&core.handle(Input::Event(source), t0), Wake::Event(source));
    let step = core.handle(Input::Observed(ipv6_read_off().into()), t0);
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Both));
    (core, step)
}

/// What a band starting on its interface does once IPv6 is read off on it, as a plan's line.
const MESH24_STARTS: &str = "mesh24: set-tx-power 15 dBm: before-start\n\
                             mesh24: start: not-started\n\
                             mesh5: nothing to do: runs\n";

/// The failure of a band's `action`, as the shell reports it.
const fn failed(action: BandActionKind) -> BandResult {
    BandResult::Failed {
        at: action,
        error: "wpa-supplicant-failed",
    }
}

/// The report of [`ready_to_start`]'s plan run with each band's result, after which the shell
/// read each band's interface as before the run: not joined, IPv6 off, nothing else.
#[track_caller]
fn ran_from_ready(plan: Plan, mesh24: BandResult, mesh5: BandResult) -> Ran {
    plan.ran(mesh24, mesh5, ipv6_read_off())
        .expect("each band's own actions")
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
    let step = core.handle(Input::Observed(PerBand::new(JOINED, JOINED).into()), t0);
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
    let read = units_as_desired(&testing::desired(UAS));
    let step = core.handle(Input::Observed(read.into()), t0);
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
fn a_first_run_leaves_each_start_to_the_next_trigger() {
    let t0 = testing::start();
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let step = core.handle(Input::Observed(fresh().into()), t0);
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Both));
    let ran = run_of(step)
        .ran(BandResult::Done, BandResult::Done, ipv6_read_off())
        .expect("every action done");
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(step.outcome(), &Outcome::Unconverged(Bands::Both));
    assert!(step.command().is_none(), "verifying runs nothing: {step:?}");
    for (band, status) in core.status().bands.iter() {
        assert_eq!(
            status.applied,
            Applied::InterfaceCreated { tx_power: None },
            "{band}"
        );
        assert_eq!(
            status
                .steps
                .as_ref()
                .map(|steps| testing::lines(steps).last().cloned()),
            Some(Some("start: not-started".to_owned())),
            "{band}"
        );
    }
}

/// ADR-225 item 1 (the owner's of 2027-01-01): a run after which a band's link is unread, and
/// nothing else is left for it, converges with that band's reason `link-unread`: the core is
/// level-triggered, so it waits for an input, and the next observation that reads the link plans
/// the band again (ADR-217 item 2). Here `mesh24`'s supplicant ended after its start, so its
/// restart waits for the link (ADR-196 item 5 as ADR-225 amends it).
#[test]
fn a_run_that_leaves_a_link_unread_converges_with_link_unread_and_the_next_reading_plans_the_band()
{
    let t0 = testing::start();
    let (mut core, step) = ready_to_start(t0);
    let stopped = Reading::Known(UnitState::Inactive);
    let after = PerBand::new(
        Readings {
            link: Reading::Unknown,
            unit: stopped,
            ..testing::READY_TO_START
        },
        testing::READY_TO_START,
    );
    let ran = run_of(step)
        .ran(BandResult::Done, BandResult::Done, after)
        .expect("every action done");
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(
        step.outcome(),
        &Outcome::Converged(PerBand::new(Settled::LinkUnread, Settled::Runs))
    );
    assert!(step.command().is_none(), "{step:?}");

    let source = EventSource::Rtnetlink;
    observes(&core.handle(Input::Event(source), t0), Wake::Event(source));
    let read = PerBand::new(
        Readings {
            unit: stopped,
            ..testing::READY_TO_START
        },
        testing::READY_TO_START,
    );
    let step = core.handle(Input::Observed(read.into()), t0);
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Mesh24));
    assert_eq!(
        run_of(step).to_string(),
        "mesh24: set-tx-power 15 dBm: before-start\n\
         mesh24: start: unit-stopped\n\
         mesh5: nothing to do: runs\n"
    );
}

#[test]
fn a_run_is_recorded_and_verified_without_running_again() {
    let t0 = testing::start();
    let (mut core, step) = ready_to_start(t0);
    let ran = run_of(step)
        .ran(
            BandResult::Done,
            BandResult::Done,
            units_as_desired(&testing::desired(GROUND)),
        )
        .expect("every action done");
    let step = core.handle(Input::Ran(ran), t0);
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
                tx_power: StartedLevel::Known(KnownLevel::Set(TxLevel::from_dbm(level)))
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
    let (mut core, step) = ready_to_start(t0);
    let plan = run_of(step);
    // mesh24's start fails after its TX power was set; mesh5 runs all.
    assert_eq!(
        plan.mesh24().actions().last().map(BandAction::kind),
        Some(BandActionKind::Start)
    );
    let ran = ran_from_ready(plan, failed(BandActionKind::Start), BandResult::Done);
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
    // The TX power set before the start reported done: its level is the interface's (ADR-225).
    assert_eq!(
        status.bands[Band::Mesh24].applied,
        Applied::InterfaceCreated {
            tx_power: Some(KnownLevel::Set(TxLevel::from_dbm(15)))
        }
    );
    assert_eq!(status.bands[Band::Mesh5].failure, None);

    // The next wake-up plans the failed band again on the interface radiod created, and leaves
    // the other alone (B16).
    let later = at(t0, secs(5.0));
    let step = core.handle(Input::Event(EventSource::WpaSupplicant), later);
    observes(&step, Wake::Event(EventSource::WpaSupplicant));
    let step = core.handle(Input::Observed(ipv6_read_off().into()), later);
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Mesh24));
    assert_eq!(run_of(step).to_string(), MESH24_STARTS);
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
    ran_from_ready(plan, failed(BandActionKind::Start), BandResult::Done)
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
    let (mut core, step) = ready_to_start(t0);
    let mut plan = run_of(step);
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
        let step = core.handle(Input::Observed(ipv6_read_off().into()), now);
        assert_eq!(
            step.outcome(),
            &Outcome::Planned(Bands::Mesh24),
            "attempt {attempt}"
        );
        plan = run_of(step);
        assert_eq!(plan.to_string(), MESH24_STARTS, "attempt {attempt}");
    }
}

#[test]
fn the_status_shows_each_bands_verdict_and_tx_power_and_never_the_passphrase() {
    let t0 = testing::start();
    let mut core = converged(UAS, t0);
    let card_max = Reading::Known(TxLevel::from_dbm(12));
    let readings = Readings { card_max, ..JOINED };
    let down = Readings {
        card_max,
        unit: Reading::Known(UnitState::Inactive),
        ..Readings::UNKNOWN
    };
    let step = core.handle(Input::Lost(Loss::DriverReload), t0);
    observes(&step, Wake::Lost(Loss::DriverReload));
    let plan = run_of(core.handle(Input::Observed(PerBand::new(readings, down).into()), t0));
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
    assert_eq!(
        mesh5.verdict.kind(),
        VerdictKind::Down(DownReasonKind::MountingForbids)
    );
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
/// wake-up tries both again, on the interface radiod created (ADR-196). The set may have applied,
/// so the record bounds the interface's level at its level (ADR-227).
#[test]
fn a_band_whose_tx_power_fails_before_its_start_is_not_started() {
    let t0 = testing::start();
    let (mut core, step) = ready_to_start(t0);
    let ran = ran_from_ready(
        run_of(step),
        failed(BandActionKind::SetTxPower),
        BandResult::Done,
    );
    let step = core.handle(Input::Ran(ran), t0);
    assert_eq!(step.outcome(), &Outcome::Unconverged(Bands::Mesh24));
    let mesh24 = &core.status().bands[Band::Mesh24];
    assert_eq!(
        mesh24.applied,
        Applied::InterfaceCreated {
            tx_power: Some(KnownLevel::AtMost(TxLevel::from_dbm(15)))
        },
        "not started, and the level it may have set a bound"
    );
    assert_eq!(
        mesh24.failure.map(|failure| failure.action),
        Some(BandActionKind::SetTxPower)
    );

    observes(
        &core.handle(Input::Event(EventSource::Nl80211), t0),
        Wake::Event(EventSource::Nl80211),
    );
    let step = core.handle(Input::Observed(ipv6_read_off().into()), t0);
    assert_eq!(run_of(step).to_string(), MESH24_STARTS);
}

/// A `SetTxPower` that failed on a running band is not recorded as set: it may have applied or
/// not (ADR-192), so the record is a bound at the higher of the level radiod did set and the
/// failed one (ADR-227), and the next wake-up sets the formula's again, rather than trust a level
/// that may never have reached the driver (before the join no read-back is compared, ADR-193
/// item 1).
#[test]
fn a_failed_set_tx_power_on_a_running_band_leaves_a_bound_and_the_next_wake_up_sets_it() {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    let card = Readings {
        card_max: Reading::Known(TxLevel::from_dbm(12)),
        ..JOINED
    };
    let read = PerBand::new(card, JOINED);
    let expected = "mesh24: set-tx-power 12 dBm: recorded-differs (15 dBm)\n\
                    mesh5: nothing to do: runs\n";
    let again = "mesh24: set-tx-power 12 dBm: not-set\n\
                 mesh5: nothing to do: runs\n";
    observes(
        &core.handle(Input::Event(EventSource::Nl80211), t0),
        Wake::Event(EventSource::Nl80211),
    );
    let plan = run_of(core.handle(Input::Observed(read.into()), t0));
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
            tx_power: StartedLevel::Known(KnownLevel::AtMost(TxLevel::from_dbm(15)))
        },
        "a bound at the level radiod set, above the one that failed, never that one as set"
    );

    observes(
        &core.handle(Input::Event(EventSource::Nl80211), t0),
        Wake::Event(EventSource::Nl80211),
    );
    let step = core.handle(Input::Observed(read.into()), t0);
    assert_eq!(run_of(step).to_string(), again);
}

#[rstest]
// A band with nothing to do has no action to fail.
#[case::a_failure_of_a_settled_band(
    UAS,
    BandResult::Done,
    failed(BandActionKind::Start),
    (Band::Mesh5, BandActionKind::Start)
)]
// With no regdomain read, a fresh node's plan sets none, though it acts.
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
        &testing::read_at_start(fresh()),
        testing::start(),
    );
    let error = plan
        .ran(mesh24, mesh5, unread())
        .expect_err("no such action");
    assert_eq!((error.band(), error.action()), refused);
    assert_eq!(error.kind(), "no-such-action");
}

/// What the shell hands the core of the test node's `mesh24` after radiod's start.
#[derive(Debug, Clone, Copy)]
enum Found {
    /// Adopted, its check passed for the desired plan.
    Adopted,
    /// Adopted, its check passed for the plan with another passphrase (the desired one changed
    /// while radiod was down).
    AdoptedWithAnotherPassphrase,
    /// Not adopted: a check failed.
    NotAdopted,
}

/// The lines of `mesh24`'s steps in the plan the step runs.
#[track_caller]
fn mesh24_lines(step: Step) -> Vec<String> {
    testing::lines(run_of(step).mesh24())
}

/// ADR-191: a band radiod has no record of is recorded as started when the shell adopted it,
/// and only then; the planner then treats it as a band it started, with its level not exact, so
/// its TX power is set once, read back at the formula's level or not (owner decision of
/// 2027-01-01, ADR-226 item 4), and a plan that differs starts it again. A band the shell did not adopt is stopped and started (`unrecorded`), and so is one
/// whose adoption its own readings contradict, as they show no interface; one whose link they
/// leave unread is stopped, and its interface waits for the reading (ADR-217). `mesh5` is read
/// [`FRESH`], so each plan runs.
#[rstest]
#[case::at_the_desired_level(
    Found::Adopted,
    joined_at(15),
    Some(Adoption::Recorded),
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::at_another_level(
    Found::Adopted,
    joined_at(18),
    Some(Adoption::Recorded),
    &["set-tx-power 15 dBm: read-back-differs (18 dBm)"]
)]
#[case::its_tx_power_unread(
    Found::Adopted,
    Readings {
        link: Reading::Known(testing::joined(Reading::Unknown, Reading::Known(MeshNolearn::On))),
        ..joined_at(15)
    },
    Some(Adoption::Recorded),
    &["set-tx-power 15 dBm: not-set"]
)]
// Without the card's maximum, a read-back is not compared (ADR-183 item 5).
#[case::its_card_maximum_unread(
    Found::Adopted,
    Readings { card_max: Reading::Unknown, ..joined_at(20) },
    Some(Adoption::Recorded),
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::before_its_join(
    Found::Adopted,
    Readings { link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)), ..joined_at(15) },
    Some(Adoption::Recorded),
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::without_its_interface(
    Found::Adopted,
    Readings { link: Reading::Known(MeshLink::NoInterface), ..Readings::UNKNOWN },
    Some(Adoption::NoInterface),
    &[
        "stop: unit-may-run (unread)",
        "create-interface: not-present",
        "ipv6-off: new-interface",
    ]
)]
#[case::its_interface_unread(
    Found::Adopted,
    Readings { link: Reading::Unknown, ..joined_at(15) },
    Some(Adoption::InterfaceUnread),
    &["stop: unit-may-run (running)"]
)]
#[case::its_unit_inactive(
    Found::Adopted,
    Readings { unit: Reading::Known(UnitState::Inactive), ..joined_at(15) },
    Some(Adoption::UnitNotRunning),
    &[
        "stop: unrecorded",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
#[case::its_unit_failed(
    Found::Adopted,
    Readings { unit: Reading::Known(UnitState::Failed), ..joined_at(15) },
    Some(Adoption::UnitNotRunning),
    &[
        "stop: unrecorded",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
#[case::its_unit_unread(
    Found::Adopted,
    Readings { unit: Reading::Unknown, ..joined_at(15) },
    Some(Adoption::UnitUnread),
    &[
        "stop: unrecorded",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
#[case::checked_for_another_plan(
    Found::AdoptedWithAnotherPassphrase,
    joined_at(15),
    Some(Adoption::Recorded),
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
#[case::not_adopted(
    Found::NotAdopted,
    joined_at(15),
    None,
    &[
        "stop: unrecorded",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
fn a_band_radiod_has_no_record_of_is_started_in_its_record_only_if_the_shell_adopted_it(
    #[case] found: Found,
    #[case] mesh24: Readings,
    #[case] adoption: Option<Adoption>,
    #[case] expected: &[&str],
) {
    let t0 = testing::start();
    let checked = match found {
        Found::Adopted => Some(testing::desired(GROUND)),
        Found::AdoptedWithAnotherPassphrase => Some(Desired::from(&testing::assessment(
            GROUND,
            OTHER_PASSPHRASE,
        ))),
        Found::NotAdopted => None,
    };
    let readings = PerBand::new(mesh24, FRESH);
    let observation = match &checked {
        None => Observation::new(readings),
        Some(checked) => Observation::new(readings)
            .adopting_mesh24(Adopted::checked(testing::mesh24_plan(checked).clone())),
    };
    let (mut core, _) = RadioCore::start(testing::desired(GROUND), t0);
    let step = core.handle(Input::Observed(observation), t0);
    assert_eq!(core.status().bands[Band::Mesh24].adoption, adoption);
    assert_eq!(mesh24_lines(step), expected);
}

#[test]
fn an_adopted_band_is_recorded_as_started_with_no_tx_power() {
    let t0 = testing::start();
    let desired = testing::desired(GROUND);
    let joined = Readings {
        link: Reading::Known(testing::JOINED_LINK),
        unit: Reading::Known(UnitState::Running),
        ..Readings::UNKNOWN
    };
    let observation = Observation::new(PerBand::new(Readings::UNKNOWN, joined))
        .adopting_mesh5(Adopted::checked(testing::mesh5_plan(&desired).clone()));
    let (mut core, _) = RadioCore::start(desired, t0);
    let _step = core.handle(Input::Observed(observation), t0);
    let status = core.status();
    assert_eq!(
        status.bands[Band::Mesh5].applied,
        Applied::Started {
            plan: (),
            tx_power: StartedLevel::Estimated
        }
    );
    assert_eq!(status.bands[Band::Mesh5].adoption, Some(Adoption::Recorded));
    assert_eq!(status.bands[Band::Mesh24].applied, Applied::Stopped);
    assert_eq!(status.bands[Band::Mesh24].adoption, None);
}

/// A band the shell adopted whose verdict keeps it down is stopped, as one radiod started.
#[test]
fn an_adopted_band_its_verdict_keeps_down_is_stopped() {
    let t0 = testing::start();
    let ground = testing::desired(GROUND);
    let joined = Readings {
        link: Reading::Known(testing::JOINED_LINK),
        unit: Reading::Known(UnitState::Running),
        ..Readings::UNKNOWN
    };
    let observation = Observation::new(PerBand::new(Readings::UNKNOWN, joined))
        .adopting_mesh5(Adopted::checked(testing::mesh5_plan(&ground).clone()));
    let (mut core, _) = RadioCore::start(testing::desired(UAS), t0);
    let plan = run_of(core.handle(Input::Observed(observation), t0));
    assert_eq!(
        core.status().bands[Band::Mesh5].adoption,
        Some(Adoption::Recorded)
    );
    assert_eq!(
        testing::lines(plan.mesh5()),
        ["stop: verdict-down (mounting-forbids-band)"]
    );
}

/// A band whose interface radiod created but whose start it has no record of (the start
/// failed, and the unit came up all the same, ADR-192) is adopted: radiod never started it. The
/// level radiod set on that interface stays the one in force (ADR-225 item 3).
#[test]
fn a_band_whose_interface_radiod_created_is_adopted() {
    let t0 = testing::start();
    let (mut core, step) = ready_to_start(t0);
    let ran = ran_from_ready(
        run_of(step),
        failed(BandActionKind::Start),
        BandResult::Done,
    );
    let _step = core.handle(Input::Ran(ran), t0);
    assert_eq!(
        core.status().bands[Band::Mesh24].applied,
        Applied::InterfaceCreated {
            tx_power: Some(KnownLevel::Set(TxLevel::from_dbm(15)))
        }
    );
    let desired = testing::desired(GROUND);
    let observation = Observation::new(PerBand::new(joined_at(15), joined_at(22)))
        .adopting_mesh24(Adopted::checked(testing::mesh24_plan(&desired).clone()));
    observes(
        &core.handle(Input::Event(EventSource::WpaSupplicant), t0),
        Wake::Event(EventSource::WpaSupplicant),
    );
    let step = core.handle(Input::Observed(observation), t0);
    assert_eq!(
        step.outcome(),
        &Outcome::NothingToDo(PerBand::new(Settled::Runs, Settled::Runs))
    );
    // The level radiod set on its own interface stays the one in force (ADR-225 item 3).
    assert_eq!(
        core.status().bands[Band::Mesh24].applied,
        Applied::Started {
            plan: (),
            tx_power: StartedLevel::Known(KnownLevel::Set(TxLevel::from_dbm(15)))
        }
    );
}

/// An adoption replaces no record of a start: radiod's own knows the level it set.
#[test]
fn an_adoption_of_a_band_radiod_has_a_record_of_changes_nothing() {
    let t0 = testing::start();
    let mut core = converged(GROUND, t0);
    let desired = testing::desired(GROUND);
    let card = Readings {
        card_max: Reading::Known(TxLevel::from_dbm(12)),
        ..JOINED
    };
    let observation = Observation::new(PerBand::new(card, JOINED))
        .adopting_mesh24(Adopted::checked(testing::mesh24_plan(&desired).clone()));
    observes(
        &core.handle(Input::Lost(Loss::NetlinkClosed), t0),
        Wake::Lost(Loss::NetlinkClosed),
    );
    let step = core.handle(Input::Observed(observation), t0);
    assert_eq!(
        core.status().bands[Band::Mesh24].adoption,
        Some(Adoption::RecordKept)
    );
    assert_eq!(
        mesh24_lines(step),
        ["set-tx-power 12 dBm: recorded-differs (15 dBm)"],
        "the record's 15 dBm, not an adopted band's unknown level"
    );
}
