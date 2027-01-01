// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the watchdog's pings on paused time: every half of the unit's timeout, none without a
//! watchdog, and a ping before a command moving the next one.

use rstest::rstest;
use skein_common::testing::{logged, secs};
use tokio::time::sleep_until;

use super::*;
use crate::Supervisor;
use crate::testing::{FailingNotifier, RecordingNotifier};

#[rstest]
#[case::none(None, None)]
#[case::zero(Some(Duration::ZERO), None)]
#[case::ten_seconds(Some(secs(10.0)), Some(secs(5.0)))]
fn the_ping_interval_is_half_the_units_timeout(
    #[case] timeout: Option<Duration>,
    #[case] interval: Option<Duration>,
) {
    assert_eq!(WatchdogTimeout::from(timeout).interval(), interval);
}

/// The instants of `notifier`'s notices, from `start`.
fn instants(notifier: &RecordingNotifier, start: Instant) -> Vec<(Duration, Notice)> {
    notifier
        .notices()
        .into_iter()
        .map(|(at, notice)| (at.duration_since(start), notice))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn pings_every_half_of_the_watchdog_timeout() {
    let start = Instant::now();
    let notifier = RecordingNotifier::default();
    let mut supervisor = Supervisor::new();
    let mut watchdog = Watchdog::new(notifier.clone(), Some(secs(10.0)).into(), start);
    for _ in 0..4 {
        sleep_until(watchdog.next_due().expect("a watchdog")).await;
        let healthy = supervisor.healthy().expect("no task ended");
        let pinged = watchdog.ping(healthy, Instant::now());
        assert!(matches!(pinged, Pinged::Sent { next: Some(_) }));
    }
    let every_five_seconds = [0.0, 5.0, 10.0, 15.0].map(|s| (secs(s), Notice::Watchdog));
    assert_eq!(instants(&notifier, start), every_five_seconds);
}

#[tokio::test(start_paused = true)]
async fn no_ping_without_a_watchdog() {
    let notifier = RecordingNotifier::default();
    let mut supervisor = Supervisor::new();
    let mut watchdog = Watchdog::new(notifier.clone(), WatchdogTimeout::OFF, Instant::now());
    assert_eq!(watchdog.next_due(), None);
    let healthy = supervisor.healthy().expect("no task ended");
    assert_eq!(watchdog.ping(healthy, Instant::now()), Pinged::Off);
    assert_eq!(notifier.notices(), []);
}

#[tokio::test(start_paused = true)]
async fn a_ping_before_a_command_moves_the_next_one() {
    let start = Instant::now();
    let notifier = RecordingNotifier::default();
    let mut supervisor = Supervisor::new();
    let mut watchdog = Watchdog::new(notifier.clone(), Some(secs(10.0)).into(), start);
    let healthy = supervisor.healthy().expect("no task ended");
    let first = watchdog.ping(healthy, start);
    assert_eq!(
        first,
        Pinged::Sent {
            next: Some(start + secs(5.0))
        }
    );
    sleep_until(start + secs(2.0)).await;
    let healthy = supervisor.healthy().expect("no task ended");
    let before_a_command = watchdog.ping(healthy, Instant::now());
    assert_eq!(
        before_a_command,
        Pinged::Sent {
            next: Some(start + secs(7.0))
        }
    );
    assert_eq!(watchdog.next_due(), Some(start + secs(7.0)));
}

#[tokio::test(start_paused = true)]
async fn a_ping_before_a_command_is_sent_once_the_next_is_beyond_the_clock() {
    let start = Instant::now();
    let notifier = RecordingNotifier::default();
    let mut supervisor = Supervisor::new();
    let mut watchdog = Watchdog::new(notifier.clone(), Some(Duration::MAX).into(), start);
    for _ in 0..2 {
        let healthy = supervisor.healthy().expect("no task ended");
        assert_eq!(watchdog.ping(healthy, start), Pinged::Sent { next: None });
        assert_eq!(watchdog.next_due(), None);
    }
    assert_eq!(
        instants(&notifier, start),
        [(Duration::ZERO, Notice::Watchdog); 2]
    );
}

#[tokio::test(start_paused = true)]
async fn a_ping_that_cannot_be_sent_is_scheduled_as_a_sent_one() {
    let start = Instant::now();
    let mut supervisor = Supervisor::new();
    let mut watchdog = Watchdog::new(FailingNotifier, Some(secs(10.0)).into(), start);
    let healthy = supervisor.healthy().expect("no task ended");
    assert_eq!(
        watchdog.ping(healthy, start),
        Pinged::Unsent {
            next: Some(start + secs(5.0))
        }
    );
    assert_eq!(watchdog.next_due(), Some(start + secs(5.0)));
}

#[tokio::test(start_paused = true)]
async fn a_ping_that_cannot_be_sent_is_logged_at_warn_level() {
    let mut supervisor = Supervisor::new();
    let mut watchdog = Watchdog::new(FailingNotifier, Some(secs(10.0)).into(), Instant::now());
    let log = logged(|| {
        let healthy = supervisor.healthy().expect("no task ended");
        let _pinged = watchdog.ping(healthy, Instant::now());
    });
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(
        log.contains(" WARN ")
            && log.contains("no WATCHDOG=1")
            && log.contains("kind=notify-watchdog")
            && log.contains("sending WATCHDOG=1 to the service manager"),
        "{log}"
    );
}
