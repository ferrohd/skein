// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! radiod's [`life`], as `main` runs it, on paused time with a fake units' port.

use std::error::Error;
use std::future::{self, Future};
use std::time::Duration;
use std::{io, iter};

use proptest::collection::vec;
use proptest::prelude::*;
use rstest::rstest;
use skein_api::radiod::{Action, BandSteps};
use skein_api::testing::PASSPHRASE;
use skein_common::radio::Band;
use skein_common::testing::assert_text_forms;
use skein_radio_core::{OutcomeKind, PERIODIC_OBSERVE, SettledKind, StopReasonKind};
use skein_runtime::testing::{FailingNotifier, RecordingNotifier, supervise};
use skein_runtime::{Exit, MainEnd, Notice, Outcome, TaskEnd, TaskName, WatchdogTimeout};
use skein_systemd::{ActiveState, UnitName};
use tokio::time::{Instant, sleep};
use tracing::Level;

use super::*;
use crate::testing::{
    Answer, FakeUnits, Node, acting, fresh_node, ground, ground_with, logging, on_paused_time,
    scripted, watchdog,
};
use crate::units::Supplicants;

/// radiod's [`life`] on `loaded` and `units` under skein-runtime's `run`, with `notifier` and
/// `watchdog`, until `until` requests the stop: how it ended, and `/state`'s snapshot once made.
async fn lived<N: Notifier + Clone>(
    loaded: &Loaded,
    units: FakeUnits,
    notifier: N,
    watchdog: WatchdogTimeout,
    until: impl Future<Output = ()>,
) -> (Outcome<Failure>, Option<watch::Receiver<State>>) {
    let mut snapshot = None;
    let outcome = supervise(notifier, watchdog, until, async |daemon: &mut Daemon<N>| {
        life(loaded, units, daemon, |receiver| snapshot = Some(receiver)).await
    })
    .await;
    (outcome, snapshot)
}

/// The instants of `notifier`'s notices `notice`.
fn sent(notifier: &RecordingNotifier, notice: Notice) -> Vec<Instant> {
    notifier
        .notices()
        .into_iter()
        .filter_map(|(at, sent)| (sent == notice).then_some(at))
        .collect()
}

/// ADR-192 item 1 on a run that began at `start` and stopped at `stop`: a ping at each read's
/// instant, and never more than `interval` without one.
fn pinged(
    pings: &[Instant],
    reads: &[(Instant, UnitName)],
    interval: Duration,
    start: Instant,
    stop: Instant,
) -> Result<(), String> {
    if let Some((at, unit)) = reads.iter().find(|(at, _)| !pings.contains(at)) {
        return Err(format!(
            "no ping right before {unit}'s read at {:?}",
            at.duration_since(start)
        ));
    }
    let instants: Vec<Instant> = [start]
        .into_iter()
        .chain(pings.iter().copied())
        .chain([stop])
        .collect();
    match instants
        .windows(2)
        .map(|pair| pair[1].duration_since(pair[0]))
        .find(|gap| *gap > interval)
    {
        Some(gap) => Err(format!("{gap:?} without a ping")),
        None => Ok(()),
    }
}

/// How long `watchdog()` leaves between two pings.
#[track_caller]
fn ping_interval() -> Duration {
    watchdog().interval().expect("the unit's watchdog")
}

/// ADR-192 item 1: a ping before each unit read, and at most half of `WatchdogSec` between two,
/// each read taking as long as its bound allows; `READY=1` once the first plan is made.
#[tokio::test(start_paused = true)]
async fn the_loop_pings_before_each_read_and_every_half_watchdog() {
    let notifier = RecordingNotifier::default();
    let inactive = Answer::State(ActiveState::Inactive);
    let bound = COMMAND_BOUND.get();
    let units = FakeUnits::answering(inactive, inactive, bound);
    let run_for = PERIODIC_OBSERVE.saturating_mul(2);
    let start = Instant::now();
    let (outcome, _) = lived(
        &ground(),
        units.clone(),
        notifier.clone(),
        watchdog(),
        sleep(run_for),
    )
    .await;
    assert!(matches!(outcome.main, MainEnd::Stopped), "{outcome:?}");
    let stop = start.checked_add(run_for).expect("a later instant");
    let pings = sent(&notifier, Notice::Watchdog);
    assert_eq!(
        pinged(&pings, &units.reads(), ping_interval(), start, stop),
        Ok(())
    );
    // The first plan's two reads, each its bound, come before READY=1.
    assert_eq!(
        sent(&notifier, Notice::Ready),
        [start
            .checked_add(bound.saturating_mul(2))
            .expect("a later instant")]
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// ADR-192 item 1 and ADR-189, whatever the units answer and however long each read takes
    /// within its bound: a ping right before every read, never more than the interval without
    /// one, and at most a run per trigger, so no spin: each trigger's reads fall within the time
    /// four reads at the bound take, at most four of them, in at most one window per trigger.
    #[test]
    fn whatever_the_units_answer_pings_never_gap_and_nothing_spins(
        node in prop_oneof![Just(Node::Fresh), Just(Node::Ground)],
        mesh24 in vec(scripted(), 1..6),
        mesh5 in vec(scripted(), 1..6),
    ) {
        let periods = 2_u32;
        let run_for = PERIODIC_OBSERVE.saturating_mul(periods).saturating_add(Duration::from_secs(1));
        let notifier = RecordingNotifier::default();
        let units = FakeUnits::scripted(mesh24, mesh5);
        let loaded = node.loaded();
        let (outcome, start) = on_paused_time(async {
            let start = Instant::now();
            let (outcome, _) = lived(&loaded, units.clone(), notifier.clone(), watchdog(), sleep(run_for)).await;
            (outcome, start)
        });
        prop_assert!(matches!(outcome.main, MainEnd::Stopped), "{:?}", outcome);
        let stop = start.checked_add(run_for).expect("a later instant");
        let reads = units.reads();
        prop_assert_eq!(pinged(&sent(&notifier, Notice::Watchdog), &reads, ping_interval(), start, stop), Ok(()));
        // One window per trigger, at the trigger: the start and each periodic observe, which the
        // core sets from the instant it asks for an observe (ADR-183 item 4).
        let windows: Vec<(Duration, usize)> = trigger_windows(&reads)
            .into_iter()
            .map(|(opened, count)| (opened.duration_since(start), count))
            .collect();
        let triggers: Vec<Duration> = (0..=periods).map(|period| PERIODIC_OBSERVE.saturating_mul(period)).collect();
        prop_assert_eq!(windows.iter().map(|&(at, _)| at).collect::<Vec<_>>(), triggers, "{:?}", windows);
        prop_assert!(windows.iter().all(|&(_, count)| (2..=4).contains(&count)), "{:?}", windows);
    }
}

/// The reads of `reads` by trigger: each window starts at a read after the last window and lasts
/// as long as four reads at radiod's bound, an observe's two and its run's two (ADR-208); each
/// window's start and the count of reads in it.
fn trigger_windows(reads: &[(Instant, UnitName)]) -> Vec<(Instant, usize)> {
    let span = COMMAND_BOUND.get().saturating_mul(4);
    let mut windows: Vec<(Instant, usize)> = Vec::new();
    for &(at, _) in reads {
        match windows.last_mut() {
            Some((opened, count)) if at.duration_since(*opened) <= span => {
                *count = count.saturating_add(1);
            }
            Some(_) | None => windows.push((at, 1)),
        }
    }
    windows
}

/// ADR-189: a band that fails at every trigger runs once per trigger, with no backoff and no spin.
/// Before S3.02 the only trigger after the start is the periodic observe, and no link is read, so
/// a provisioned node's bands whose units run are stopped first (ADR-196 item 4, ADR-225 item 2):
/// the stop has no port, so both units are read at each observe and after each run, at the start
/// and once per `PERIODIC_OBSERVE`.
#[tokio::test(start_paused = true)]
async fn a_band_that_fails_at_every_trigger_runs_once_per_periodic_observe() {
    let units = FakeUnits::active();
    let periods = 3_u32;
    let run_for = PERIODIC_OBSERVE
        .saturating_mul(periods)
        .saturating_add(Duration::from_secs(1));
    let start = Instant::now();
    let (outcome, snapshot) = lived(
        &ground(),
        units.clone(),
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(run_for),
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    // The observe's two reads and its run's verification's two.
    let [mesh24, mesh5] = band_units();
    assert_eq!(
        reads_since(&units, start),
        at_each_trigger(periods, &[&mesh24, &mesh5, &mesh24, &mesh5])
    );
    let snapshot = snapshot.expect("started");
    let state = snapshot.borrow();
    assert_eq!(state.plan.outcome(), OutcomeKind::Unconverged);
    // Each band's running unit stopped, again at every trigger; its interface waits for the
    // link (ADR-225 item 2).
    let stop = acting(&[Action::Stop(StopReasonKind::UnitMayRun)]);
    assert_eq!(state.plan.bands()[Band::Mesh24], stop);
    assert_eq!(state.plan.bands()[Band::Mesh5], stop);
}

/// #925 (ADR-217 item 2, ADR-225 item 1): radiod reads no link before S3.02, so a provisioned
/// node whose units are stopped waits for its links, S3.01m's steady state on a node: nothing to
/// do, each band `link-unread`, and no run, whose verification would read both units again; only
/// the observe's two reads, at the start and once per `PERIODIC_OBSERVE`. A unit read inactive or
/// failed may not run (ADR-196 item 4), so neither is stopped.
#[rstest]
#[case::inactive(ActiveState::Inactive)]
#[case::failed(ActiveState::Failed)]
#[tokio::test(start_paused = true)]
async fn a_provisioned_node_with_stopped_units_waits_for_its_links(#[case] stopped: ActiveState) {
    let stopped = Answer::State(stopped);
    let units = FakeUnits::answering(stopped, stopped, Duration::ZERO);
    let periods = 3_u32;
    let run_for = PERIODIC_OBSERVE
        .saturating_mul(periods)
        .saturating_add(Duration::from_secs(1));
    let start = Instant::now();
    let (outcome, snapshot) = lived(
        &ground(),
        units.clone(),
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(run_for),
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    let [mesh24, mesh5] = band_units();
    assert_eq!(
        reads_since(&units, start),
        at_each_trigger(periods, &[&mesh24, &mesh5])
    );
    let snapshot = snapshot.expect("started");
    let state = snapshot.borrow();
    assert_eq!(state.plan.outcome(), OutcomeKind::NothingToDo);
    let waits = BandSteps::Settled(SettledKind::LinkUnread);
    assert_eq!(state.plan.bands()[Band::Mesh24], waits);
    assert_eq!(state.plan.bands()[Band::Mesh5], waits);
}

/// Each band's unit, as radiod reads it.
fn band_units() -> [UnitName; 2] {
    let supplicants = Supplicants::new();
    [Band::Mesh24, Band::Mesh5].map(|band| supplicants.unit(band).clone())
}

/// `units`' reads, each at its time since `start`.
fn reads_since(units: &FakeUnits, start: Instant) -> Vec<(Duration, UnitName)> {
    units
        .reads()
        .into_iter()
        .map(|(at, unit)| (at.duration_since(start), unit))
        .collect()
}

/// `per_trigger`'s reads at each trigger of `periods` periodic observes: the start's, then one
/// each `PERIODIC_OBSERVE`.
fn at_each_trigger(periods: u32, per_trigger: &[&UnitName]) -> Vec<(Duration, UnitName)> {
    (0..=periods)
        .flat_map(|period| {
            let at = PERIODIC_OBSERVE.saturating_mul(period);
            per_trigger.iter().map(move |&unit| (at, unit.clone()))
        })
        .collect()
}

/// One snapshot per step (#659): after the first plan's, each step publishes once, a verification
/// and an observe included.
#[tokio::test(start_paused = true)]
async fn each_step_publishes_one_snapshot() {
    let active = Answer::State(ActiveState::Active);
    // A read that takes time lets the counter see each snapshot before the next; running units
    // are stopped at every trigger (ADR-225 item 2), so each trigger plans, runs and verifies.
    let units = FakeUnits::answering(active, active, Duration::from_millis(100));
    let mut counter = None;
    let outcome = supervise(
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(PERIODIC_OBSERVE.saturating_add(Duration::from_secs(10))),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            life(&ground(), units, daemon, |mut receiver| {
                counter = Some(tokio::spawn(async move {
                    let mut published = 0_u32;
                    while receiver.changed().await.is_ok() {
                        published = published.saturating_add(1);
                    }
                    published
                }));
            })
            .await
        },
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    let published = counter.expect("started").await.expect("counted");
    // The first run's verification; at the periodic observe, its observe, its plan and its run's
    // verification.
    assert_eq!(published, 4);
}

#[tokio::test(start_paused = true)]
async fn the_stop_ends_the_loop_with_stopping() {
    let notifier = RecordingNotifier::default();
    let (outcome, _) = lived(
        &fresh_node(),
        FakeUnits::inactive(),
        notifier.clone(),
        watchdog(),
        sleep(Duration::from_secs(1)),
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    let notices: Vec<Notice> = notifier.notices().into_iter().map(|(_, n)| n).collect();
    assert_eq!(notices.last(), Some(&Notice::Stopping), "{notices:?}");
    assert!(notices.contains(&Notice::Ready), "{notices:?}");
}

/// #840's review (2027-01-01): no command runs once the stop is requested, the first plan's
/// included when the stop comes while radiod makes it; nor is `READY=1` sent (#1006).
#[tokio::test(start_paused = true)]
async fn a_stop_during_the_start_runs_no_command() {
    let active = Answer::State(ActiveState::Active);
    // The first plan's two reads take 200 ms; the stop comes after 50. Running units are stopped
    // (ADR-225 item 2), so the first plan asks for a run.
    let units = FakeUnits::answering(active, active, Duration::from_millis(100));
    let notifier = RecordingNotifier::default();
    let (outcome, snapshot) = lived(
        &ground(),
        units.clone(),
        notifier.clone(),
        WatchdogTimeout::OFF,
        sleep(Duration::from_millis(50)),
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    // The first plan asks for a run, whose reads would follow.
    let snapshot = snapshot.expect("started");
    assert_eq!(snapshot.borrow().plan.outcome(), OutcomeKind::Planned);
    assert_eq!(units.reads().len(), 2, "{:?}", units.reads());
    assert_eq!(
        sent(&notifier, Notice::Ready),
        [],
        "{:?}",
        notifier.notices()
    );
}

/// ADR-206 item 1: a supervised task's end ends the loop, and no ping follows it. radiod's
/// failure holds the end among its sources, so skein-runtime's drain does not log it twice (#1006).
#[tokio::test(start_paused = true)]
async fn a_supervised_tasks_end_ends_the_loop_with_no_later_ping() {
    let notifier = RecordingNotifier::default();
    let ends_after = Duration::from_secs(7);
    let start = Instant::now();
    let outcome = supervise(
        notifier.clone(),
        watchdog(),
        future::pending(),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            daemon
                .supervisor()
                .spawn(TaskName::new("ends"), move |_stop| async move {
                    sleep(ends_after).await;
                    Ok::<(), io::Error>(())
                });
            life(&fresh_node(), FakeUnits::inactive(), daemon, drop).await
        },
    )
    .await;
    let MainEnd::Failed(failure @ Failure::Task(_)) = &outcome.main else {
        panic!("not a task's end: {outcome:?}");
    };
    let failure: &(dyn Error + 'static) = failure;
    assert!(
        iter::successors(Some(failure), |&error| error.source())
            .any(|error| error.downcast_ref::<TaskEnd>().is_some()),
        "{failure:?}"
    );
    let ended = start.checked_add(ends_after).expect("a later instant");
    // At the end itself, not at the next ping's check (10 s), as the loop waits for it.
    assert_eq!(sent(&notifier, Notice::Stopping), [ended]);
    let pings = sent(&notifier, Notice::Watchdog);
    assert_eq!(
        pings.last().map(|at| at.duration_since(start)),
        Some(ping_interval()),
        "{pings:?}"
    );
    assert!(pings.iter().all(|at| *at < ended), "{pings:?}");
}

/// A notifier that cannot send: its pings are logged and end nothing (#842, owner decision of
/// 2027-01-01), so radiod makes its first plan; `READY=1`'s failure then ends it before any
/// command, after the first plan's two reads.
#[tokio::test(start_paused = true)]
async fn a_notifier_that_cannot_send_ends_radiod_at_ready_before_any_command() {
    let units = FakeUnits::inactive();
    let (outcome, snapshot) = lived(
        &ground(),
        units.clone(),
        FailingNotifier,
        watchdog(),
        future::pending(),
    )
    .await;
    assert!(
        matches!(outcome.main, MainEnd::Failed(Failure::Ready(_))),
        "{outcome:?}"
    );
    assert_eq!(units.reads().len(), 2, "{:?}", units.reads());
    assert!(snapshot.is_some(), "the first plan was made");
}

/// The plan lines at `level` in `log`.
fn plan_lines(log: &str, level: &str) -> usize {
    log.lines()
        .filter(|line| line.trim_start().starts_with(level) && line.contains(": plan "))
        .count()
}

/// #840's review (2027-01-01): a settled node plans the same `nothing-to-do` at every periodic
/// observe, which is logged at debug after the first time, so the log keeps every plan without two
/// lines a minute.
#[tokio::test(start_paused = true)]
async fn a_nothing_to_do_the_same_as_the_last_plan_is_logged_at_debug() {
    let (captured, _logging) = logging(Level::DEBUG);
    let run_for = PERIODIC_OBSERVE
        .saturating_mul(2)
        .saturating_add(Duration::from_secs(1));
    let (outcome, _) = lived(
        &fresh_node(),
        FakeUnits::inactive(),
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(run_for),
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    let log = captured.text();
    // The first plan's two bands, then both bands' at each of two periodic observes.
    assert_eq!(
        (plan_lines(&log, "INFO"), plan_lines(&log, "DEBUG")),
        (2, 4),
        "{log}"
    );
}

/// #840's review (2027-01-01): a provisioned node's run, verification and periodic observe leave
/// the passphrase in neither the log, at every level, nor `/state`'s snapshot; neither does a
/// passphrase the validator refuses.
#[rstest]
#[case::valid(PASSPHRASE)]
#[case::not_printable(b"correct horse battery\x07\n")]
#[tokio::test(start_paused = true)]
async fn the_passphrase_is_in_neither_the_log_nor_the_snapshot(#[case] passphrase: &'static [u8]) {
    let secret = PASSPHRASE.trim_ascii_end();
    assert!(passphrase.starts_with(secret));
    let (captured, _logging) = logging(Level::TRACE);
    let (outcome, snapshot) = lived(
        &ground_with(passphrase),
        FakeUnits::active(),
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(PERIODIC_OBSERVE.saturating_add(Duration::from_secs(1))),
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    let log = captured.text();
    let json = serde_json::to_string(&*snapshot.expect("started").borrow()).expect("JSON");
    let contains = |text: &str| text.as_bytes().windows(secret.len()).any(|w| w == secret);
    assert!(!contains(&log), "{log}");
    assert!(!contains(&json), "{json}");
    assert!(log.contains(": plan "), "the test logged no plan: {log}");
}

/// #659 (2027-01-01): every plan is logged with its reasons, as `/state` keeps only the last; an
/// action that fails is logged once, with its error's chain. The log of a provisioned node's start,
/// its first run and its verification, radiod's own lines.
#[tokio::test(start_paused = true)]
async fn the_log_of_a_start_a_run_and_its_verification() {
    let (captured, _logging) = logging(Level::DEBUG);
    let (outcome, _) = lived(
        &ground(),
        FakeUnits::active(),
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(Duration::from_secs(1)),
    )
    .await;
    assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
    let radiods: Vec<String> = captured
        .text()
        .lines()
        .filter(|line| line.contains(" skein_radiod::"))
        .map(str::to_owned)
        .collect();
    insta::assert_snapshot!(radiods.join("\n"));
}

/// R-A of #840's re-review: each leaf cause is its own kind, a start's error included.
#[rstest]
#[case::a_task_that_ended(
    Failure::from(TaskEnd::Returned { task: TaskName::new("api") }),
    FailureKind::Task
)]
#[case::no_start_observe(Failure::from(StartError::NoStartObserve), FailureKind::NoStartObserve)]
#[case::a_task_that_ended_at_the_start(
    Failure::from(StartError::Task(TaskEnd::Returned { task: TaskName::new("api") })),
    FailureKind::Task
)]
fn a_failure_is_its_leaf_causes_kind(#[case] failure: Failure, #[case] kind: FailureKind) {
    assert_eq!(failure.kind(), kind);
}

#[test]
fn every_failure_kind_has_its_text_form() {
    assert_text_forms::<FailureKind>(&[
        "config-load-cancelled",
        "systemd-unreachable",
        "no-start-observe",
        "first-plan-invalid",
        "not-ready",
        "task-ended",
    ]);
}
