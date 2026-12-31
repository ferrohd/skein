// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the containers' files, in a temporary directory laid out like simhost's.

use rstest::rstest;
use skein_common::testing::node_id;
use skein_systemd::ActiveState;
use tempfile::TempDir;

use super::*;
use crate::fs::testing::mode_of;
use crate::testbed::fakes::{Call, CallLog, FakeUnits, Rule};
use crate::testbed::plan::Plan;
use crate::testbed::plan::testing::TEST_PASSPHRASE;
use crate::testbed::units::Unit;

/// simhost's layout under `dir`.
fn paths(dir: &TempDir) -> ContainerPaths {
    ContainerPaths {
        config: dir.path().join("etc/nixos-containers"),
        state: dir.path().join("var/lib/nixos-containers"),
        profiles: dir.path().join("nix/var/nix/profiles/per-container"),
        gcroots: dir.path().join("nix/var/nix/gcroots/per-container"),
    }
}

/// Writes the files of every container of `plan`, with the namespaces at `/run/netns`.
fn write(plan: &Plan, paths: &ContainerPaths) -> Result<(), FileError> {
    plan.containers()
        .try_for_each(|c| ContainerFiles::of(c, Path::new("/run/netns")).write(paths))
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("readable")
}

/// Every file and directory under `dir`, relative to it, sorted.
fn tree(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).expect("listable") {
            let path = entry.expect("entry").path();
            let relative = path.strip_prefix(dir).expect("below").display().to_string();
            if path.is_dir() {
                pending.push(path);
            }
            found.push(relative);
        }
    }
    found.sort();
    found
}

#[test]
fn a_container_is_the_instance_of_the_template_named_like_its_namespace() {
    assert_eq!(
        Unit::Container(node_id(7)).to_string(),
        "container@skein-7.service"
    );
    assert_eq!(name(node_id(254)), "skein-254");
}

#[rstest]
#[case::a_nodes_namespace("skein-7", Some(node_id(7)))]
#[case::an_euds_namespace("skein-7-eud", None)]
#[case::a_leading_zero("skein-07", None)]
#[case::another_name("probe", None)]
fn only_a_name_skein_sim_gives_names_a_container(#[case] file: &str, #[case] node: Option<NodeId>) {
    assert_eq!(node_named(file), node);
}

#[test]
fn a_container_gets_its_configuration_and_a_fresh_root_with_its_persist_files() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    write(&Plan::of_nodes([(node_id(7), None)]), &paths).expect("written");

    let config = paths.config.join("skein-7.conf");
    assert_eq!(
        read(&config),
        "SYSTEM_PATH=/nix/store/test-nixos-system-skein-sim\n\
         PRIVATE_NETWORK=1\n\
         NETWORK_NAMESPACE_PATH=/run/netns/skein-7\n\
         EXTRA_NSPAWN_FLAGS=--link-journal=no\n"
    );
    let root = paths.state.join("skein-7");
    let persist = root.join("persist/skein");
    assert_eq!(read(&persist.join("node.toml")), "[node]\nid = 7\n");
    assert_eq!(
        read(&persist.join("mesh-passphrase")).as_bytes(),
        TEST_PASSPHRASE,
        "no trailing newline: the node keeps every other byte (ADR-077)"
    );
    for (path, expected) in [
        (config.as_path(), 0o644),
        (paths.state.as_path(), 0o700),
        (root.as_path(), 0o755),
        (&root.join("persist"), 0o755),
        (persist.as_path(), 0o755),
        (&persist.join("node.toml"), 0o644),
        (&persist.join("mesh-passphrase"), 0o600),
    ] {
        assert_eq!(mode_of(path), expected, "{}", path.display());
    }
    assert_eq!(
        tree(&root),
        [
            "persist",
            "persist/skein",
            "persist/skein/mesh-passphrase",
            "persist/skein/node.toml"
        ]
    );
}

#[test]
fn a_root_an_earlier_run_left_is_not_reused_nor_removed() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    let stale = paths.state.join("skein-7/var/lib");
    fs::create_dir_all(&stale).expect("stale root");
    let Err(FileError { source, .. }) = write(&Plan::of_nodes([(node_id(7), None)]), &paths) else {
        panic!("a stale root was reused");
    };
    assert_eq!(source.kind(), io::ErrorKind::AlreadyExists);
    assert!(stale.exists(), "left as it was: this write did not make it");
    assert!(
        !paths.config.join("skein-7.conf").exists(),
        "the configuration this write made is removed"
    );
}

#[test]
fn a_container_whose_files_cannot_all_be_written_leaves_none() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    // The template's directory of configurations, shared by every container, and a file where
    // the roots' directory goes: the root cannot be made, whoever runs the test.
    fs::create_dir_all(&paths.config).expect("configurations");
    fs::create_dir_all(paths.state.parent().expect("a parent")).expect("parent");
    fs::write(&paths.state, "").expect("a file in its place");
    let before = tree(dir.path());
    let Err(FileError { action, .. }) = write(&Plan::of_nodes([(node_id(7), None)]), &paths) else {
        panic!("written without a roots' directory");
    };
    assert_eq!(action, FileAction::Create);
    assert_eq!(tree(dir.path()), before);
}

#[test]
fn a_write_that_failed_is_undone_root_first_and_its_configuration_stays_with_a_root_that_does() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    write(
        &Plan::of_nodes([(node_id(3), None), (node_id(4), None)]),
        &paths,
    )
    .expect("written");
    unwrite(
        &paths.config_file(node_id(3)),
        Some(&paths.root(node_id(3))),
    );
    assert!(!paths.root(node_id(3)).exists() && !paths.config_file(node_id(3)).exists());

    // A root that cannot be removed as a directory, whoever runs the test.
    fs::remove_dir_all(paths.root(node_id(4))).expect("root");
    fs::write(paths.root(node_id(4)), "").expect("a file in its place");
    unwrite(
        &paths.config_file(node_id(4)),
        Some(&paths.root(node_id(4))),
    );
    assert_eq!(
        list(&paths).expect("listed"),
        [node_id(4)],
        "a leftover clean finds"
    );
}

/// What a root holds where its `var/empty` goes.
#[derive(Debug, Clone, Copy)]
enum Var {
    /// A directory of its own.
    Own,
    /// `var` links to a directory outside the root that has an `empty`.
    LinkOut,
    /// Nothing.
    Missing,
}

#[rstest]
#[case::its_own(Var::Own, true)]
#[case::a_link_out_of_the_root(Var::LinkOut, false)]
#[case::nothing(Var::Missing, false)]
fn the_immutable_directory_is_looked_for_inside_the_root_alone(
    #[case] var: Var,
    #[case] found: bool,
) {
    let dir = tempfile::tempdir().expect("temporary directory");
    let outside = dir.path().join("outside");
    fs::create_dir_all(outside.join("empty")).expect("a directory outside the root");
    let root = dir.path().join("root");
    fs::create_dir(&root).expect("root");
    match var {
        Var::Own => fs::create_dir_all(root.join(IMMUTABLE_DIR)).expect("var/empty"),
        Var::LinkOut => {
            std::os::unix::fs::symlink(&outside, root.join("var")).expect("var link");
        }
        Var::Missing => {}
    }
    let opened = open_inside(&root, IMMUTABLE_DIR).expect("opened or absent");
    assert_eq!(opened.is_some(), found);
}

#[test]
fn the_immutable_directory_of_a_root_that_is_not_there_is_absent() {
    let dir = tempfile::tempdir().expect("temporary directory");
    assert!(
        open_inside(&dir.path().join("no-root"), IMMUTABLE_DIR)
            .expect("absent")
            .is_none()
    );
}

#[test]
fn removal_takes_every_file_of_its_container_and_no_other() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    write(
        &Plan::of_nodes([(node_id(3), None), (node_id(4), None)]),
        &paths,
    )
    .expect("written");
    // What the template and the container's boot add.
    for node in ["skein-3", "skein-4"] {
        for made in [
            paths.profiles.join(node),
            paths.gcroots.join(node),
            paths.state.join(node).join("var/empty"),
            paths.state.join(node).join("var/log/journal/0123"),
        ] {
            fs::create_dir_all(made).expect("made by the template");
        }
    }
    let before = tree(dir.path());

    remove_files(&paths, node_id(3)).expect("removed");
    let left: Vec<String> = before
        .iter()
        .filter(|path| !path.contains("skein-3"))
        .cloned()
        .collect();
    assert_eq!(tree(dir.path()), left);

    remove_files(&paths, node_id(3)).expect("nothing left to remove");
    remove_files(&paths, node_id(9)).expect("never made");
    assert_eq!(tree(dir.path()), left);
}

#[test]
fn a_root_that_cannot_be_removed_keeps_its_configuration_so_the_container_stays_a_leftover() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    write(&Plan::of_nodes([(node_id(5), None)]), &paths).expect("written");
    // A file where the root is: removing it as a directory fails, whoever runs the test.
    let root = paths.state.join("skein-5");
    fs::remove_dir_all(&root).expect("root");
    fs::write(&root, "").expect("a file in its place");
    fs::create_dir_all(paths.profiles.join("skein-5")).expect("profile directory");

    let Err(FileError { action, .. }) = remove_files(&paths, node_id(5)) else {
        panic!("removed a root that is not a directory");
    };
    assert_eq!(action, FileAction::Remove);
    assert!(
        paths.profiles.join("skein-5").exists(),
        "nothing after the root removed"
    );
    assert_eq!(list(&paths).expect("listed"), [node_id(5)]);
}

#[test]
fn the_leftovers_are_the_containers_whose_configuration_exists() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    assert_eq!(list(&paths).expect("no directory yet"), []);
    write(
        &Plan::of_nodes([(node_id(12), None), (node_id(3), None)]),
        &paths,
    )
    .expect("written");
    for other in ["probe.conf", "skein-3-eud.conf", "skein-05.conf", "skein-8"] {
        fs::write(paths.config.join(other), "").expect("another file");
    }
    // A root whose configuration is gone was removed before it, so it is no leftover of its own.
    fs::create_dir(paths.state.join("skein-6")).expect("root");
    assert_eq!(list(&paths).expect("listed"), [node_id(3), node_id(12)]);
}

#[tokio::test]
async fn a_container_boots_once_its_files_are_written_and_is_stopped_before_they_go() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    let log = CallLog::default().watching([paths.config_file(node_id(7)), paths.root(node_id(7))]);
    let units = FakeUnits::new(&log, ActiveState::Inactive);
    let containers = NodeContainers::new(units, paths.clone(), Path::new("/run/netns"));
    let plan = Plan::of_nodes([(node_id(7), None)]);
    let container = plan.containers().next().expect("a container");

    let prepared = containers.prepare(container).await.expect("prepared");
    assert_eq!(log.calls(), [], "writing its files asks systemd nothing");
    containers.boot(&prepared).await.expect("booted");
    containers.remove(prepared).await.expect("removed");
    // Booted with its files there; stopped while they are, and they go after.
    assert_eq!(
        log.watched_calls(),
        [
            (
                Call::StartUnit(Unit::Container(node_id(7))),
                vec![true, true]
            ),
            (
                Call::StopUnit(Unit::Container(node_id(7))),
                vec![true, true]
            ),
        ]
    );
    assert!(!paths.config_file(node_id(7)).exists() && !paths.root(node_id(7)).exists());
}

#[tokio::test]
async fn a_container_that_does_not_stop_keeps_its_files_and_stays_a_leftover() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    let log = CallLog::with([Rule::fail(Call::StopUnit(Unit::Container(node_id(7))))]);
    let units = FakeUnits::new(&log, ActiveState::Active);
    let containers = NodeContainers::new(units, paths.clone(), Path::new("/run/netns"));
    let plan = Plan::of_nodes([(node_id(7), None)]);
    let prepared = containers
        .prepare(plan.containers().next().expect("a container"))
        .await
        .expect("prepared");

    let Err(failed) = containers.remove(prepared).await else {
        panic!("removed a container that did not stop");
    };
    assert_eq!(failed.kind(), "job-failed");
    assert!(paths.root(node_id(7)).exists(), "its root stays");
    assert_eq!(containers.list().await.expect("listed"), [node_id(7)]);

    // The next run's clean finds it, and removes it the same way.
    let Err(again) = containers.remove_leftover(node_id(7)).await else {
        panic!("removed a container that did not stop");
    };
    assert_eq!(again.kind(), "job-failed");
    assert_eq!(
        log.calls(),
        [Call::StopUnit(Unit::Container(node_id(7))); 2],
        "stopped before anything is removed"
    );
}

#[tokio::test]
async fn a_node_shuts_down_as_a_stop_and_crashes_as_a_kill_whose_restart_is_stopped_and_both_keep_its_files()
 {
    let dir = tempfile::tempdir().expect("temporary directory");
    let paths = paths(&dir);
    let log = CallLog::default().watching([paths.config_file(node_id(7)), paths.root(node_id(7))]);
    let units = FakeUnits::new(&log, ActiveState::Active);
    let containers = NodeContainers::new(units, paths.clone(), Path::new("/run/netns"));
    let plan = Plan::of_nodes([(node_id(7), None)]);
    let prepared = containers
        .prepare(plan.containers().next().expect("a container"))
        .await
        .expect("prepared");
    let unit = Unit::Container(node_id(7));

    containers.shut_down(&prepared).await.expect("shut down");
    containers.boot(&prepared).await.expect("booted again");
    containers.crash(&prepared).await.expect("crashed");
    // The kill of its init first; then the stop, which cancels the restart the template makes of a
    // unit that failed; then the reset, so its start rate limit never refuses the next boot. Its files stay
    // for that boot.
    let both = vec![true, true];
    assert_eq!(
        log.watched_calls(),
        [
            (Call::StopUnit(unit), both.clone()),
            (Call::StartUnit(unit), both.clone()),
            (Call::KillContainer(node_id(7)), both.clone()),
            (Call::StopUnit(unit), both.clone()),
            (Call::ResetFailed(unit), both),
        ]
    );

    // A kill that fails stops the crash there.
    let refusing = CallLog::with([Rule::fail(Call::KillContainer(node_id(7)))]);
    let units = FakeUnits::new(&refusing, ActiveState::Active);
    let containers = NodeContainers::new(units, paths, Path::new("/run/netns"));
    let failed = containers.crash(&prepared).await;
    assert_eq!(failed.map_err(|e| e.kind()), Err("dbus"));
    assert_eq!(refusing.calls(), [Call::KillContainer(node_id(7))]);
}
