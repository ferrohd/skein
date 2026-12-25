// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the medium on fake units: its configuration written and removed, wmediumd started,
//! stopped or refused, and the watch of its socket.

use std::future;
use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use skein_common::testing::node_id;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::*;
use crate::testbed::fakes::{Call, CallLog, FakeUnits, Rule};
use crate::testbed::plan::Plan;
use crate::testbed::systemd::ActiveState;

/// Where the medium of [`medium_in`] reads its configuration.
fn config_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("wmediumd/wmediumd.cfg")
}

/// A medium of a run of two nodes in `dir` on the units `units` makes of its socket's path, its
/// configuration's path, and the configuration.
fn medium_in(
    dir: &tempfile::TempDir,
    units: impl FnOnce(&Path) -> FakeUnits,
) -> (Wmediumd<FakeUnits>, FakeUnits, PathBuf, WmediumdConfig) {
    let config = config_in(dir);
    let socket = dir.path().join("wmediumd.sock");
    let units = units(&socket);
    let plan = Plan::of_nodes([1, 2].map(|n| (node_id(n), None)));
    let medium = Wmediumd::new(units.clone(), &config, &socket);
    (medium, units, config, WmediumdConfig::of(&plan))
}

#[tokio::test]
async fn wmediumd_starts_once_its_configuration_is_in_place_and_is_watched_once_it_listens() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let log = CallLog::default().watching([config_in(&dir)]);
    let (mut medium, units, path, config) = medium_in(&dir, |socket| {
        FakeUnits::new(&log, ActiveState::Inactive).listening_on(socket)
    });
    let (started, _watch) = medium.start(&config).await.expect("started");
    // The state first; the configuration in place when the unit starts.
    assert_eq!(
        log.watched_calls(),
        [
            (Call::UnitState(Unit::Wmediumd), vec![false]),
            (Call::StartUnit(Unit::Wmediumd), vec![true]),
        ]
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("configuration"),
        config.to_string()
    );
    // Connected once it listens: the connection waits to be accepted.
    let listener = units.listener().expect("wmediumd listens");
    listener.set_nonblocking(true).expect("non-blocking");
    assert!(listener.accept().is_ok(), "connected to wmediumd's socket");

    medium.stop(started).await.expect("stopped");
    assert_eq!(
        log.watched_calls().last(),
        Some(&(Call::StopUnit(Unit::Wmediumd), vec![true]))
    );
    assert!(!path.exists(), "the configuration goes once it stopped");
}

#[tokio::test]
async fn a_wmediumd_that_already_runs_is_refused_and_left_as_it_is() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let log = CallLog::default();
    let (mut medium, _, path, config) =
        medium_in(&dir, |_| FakeUnits::new(&log, ActiveState::Active));
    let Err(refused) = medium.start(&config).await else {
        panic!("started beside a running wmediumd");
    };
    assert_eq!(refused.kind(), "already-running");
    assert_eq!(log.calls(), [Call::UnitState(Unit::Wmediumd)]);
    assert!(!path.exists(), "its configuration is not touched");
}

#[tokio::test]
async fn a_start_that_fails_half_way_stops_the_unit_and_removes_the_configuration() {
    for (failing, listening, kind) in [
        (vec![Call::StartUnit(Unit::Wmediumd)], true, "job-failed"),
        // Started, but nothing listens: the connection fails.
        (vec![], false, "io"),
    ] {
        let dir = tempfile::tempdir().expect("temporary directory");
        let log = CallLog::with(failing.iter().copied().map(Rule::fail));
        let (mut medium, _, path, config) = medium_in(&dir, |socket| {
            let units = FakeUnits::new(&log, ActiveState::Inactive);
            if listening {
                units.listening_on(socket)
            } else {
                units
            }
        });
        let Err(failed) = medium.start(&config).await else {
            panic!("{failing:?}: started");
        };
        assert_eq!(failed.kind(), kind, "{failing:?}");
        assert_eq!(
            log.calls(),
            [
                Call::UnitState(Unit::Wmediumd),
                Call::StartUnit(Unit::Wmediumd),
                Call::StopUnit(Unit::Wmediumd),
            ],
            "{failing:?}"
        );
        assert!(!path.exists(), "{failing:?}: the configuration is removed");
    }
}

#[tokio::test]
async fn the_watch_completes_once_wmediumd_closes_its_socket() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let (mut medium, units, _, config) = medium_in(&dir, |socket| {
        FakeUnits::new(&CallLog::default(), ActiveState::Inactive).listening_on(socket)
    });
    let (_started, mut watch) = medium.start(&config).await.expect("started");
    let listener = units.listener().expect("wmediumd listens");
    let (connection, _) = listener.accept().expect("the watch's connection");
    drop(connection);
    tokio::time::timeout(Duration::from_secs(10), watch.stopped())
        .await
        .expect("the watch completes");
}

#[tokio::test]
async fn clean_stops_a_wmediumd_left_running_and_removes_any_configuration() {
    for (state, configured, leftover, stopped) in [
        (ActiveState::Inactive, false, MediumLeftover::Nothing, false),
        (
            ActiveState::Failed,
            true,
            MediumLeftover::Configuration,
            false,
        ),
        (ActiveState::Active, true, MediumLeftover::Running, true),
        (
            ActiveState::Activating,
            false,
            MediumLeftover::Running,
            true,
        ),
    ] {
        let dir = tempfile::tempdir().expect("temporary directory");
        let log = CallLog::default();
        let (mut medium, _, path, config) = medium_in(&dir, |_| FakeUnits::new(&log, state));
        if configured {
            write_config(&path, &config.to_string())
                .await
                .expect("left");
        }
        assert_eq!(medium.clean().await.expect("cleaned"), leftover, "{state}");
        let expected: Vec<Call> = [Call::UnitState(Unit::Wmediumd)]
            .into_iter()
            .chain(stopped.then_some(Call::StopUnit(Unit::Wmediumd)))
            .collect();
        assert_eq!(log.calls(), expected, "{state}");
        assert!(!path.exists(), "{state}");
    }
}

#[tokio::test]
async fn the_configuration_is_written_for_root_alone_and_removed_with_a_half_written_one() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("wmediumd/wmediumd.cfg");
    write_config(&path, "ifaces : {};\n")
        .await
        .expect("written");
    assert_eq!(
        std::fs::read_to_string(&path).expect("readable"),
        "ifaces : {};\n"
    );
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!staged(&path).exists(), "renamed into place");

    // A killed run's half-written configuration goes with the configuration.
    std::fs::write(staged(&path), "ifaces").expect("half written");
    assert!(remove_config(&path).await.expect("removed"));
    assert!(!path.exists() && !staged(&path).exists());
    assert!(!remove_config(&path).await.expect("nothing to remove"));
}

#[tokio::test]
async fn a_configuration_that_cannot_be_put_in_place_leaves_nothing_half_written() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("wmediumd.cfg");
    // A directory that is not empty where the configuration goes: the rename fails, whoever
    // runs the test.
    std::fs::create_dir_all(path.join("taken")).expect("in the way");
    let Err(PortError::File { action, .. }) = write_config(&path, "ifaces : {};\n").await else {
        panic!("renamed over a directory");
    };
    assert_eq!(action, FileAction::Write);
    assert!(
        !staged(&path).exists(),
        "the half-written configuration is removed"
    );
}

/// A task that runs until aborted, and the receiver that completes once it ended.
fn task() -> (JoinHandle<()>, oneshot::Receiver<()>) {
    let (ended, receiver) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let _ended = ended;
        future::pending::<()>().await;
    });
    (task, receiver)
}

/// Whether the task of `ended` ends within a minute of paused time.
async fn ends(ended: &mut oneshot::Receiver<()>) -> bool {
    tokio::time::timeout(Duration::from_secs(60), ended)
        .await
        .is_ok()
}

#[tokio::test(start_paused = true)]
async fn the_watch_of_a_started_medium_ends_with_it() {
    let (task, mut ended) = task();
    let (stream, _other) = UnixStream::pair().expect("a socket pair");
    let started = StartedWmediumd {
        watcher: AbortOnDropHandle::new(task),
        wserver: Wserver::over(stream),
    };
    assert!(
        !ends(&mut ended).await,
        "the watch runs while the medium does"
    );
    drop(started);
    assert!(ends(&mut ended).await, "the watch ended with the medium");
}
