// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the file helpers, in a temporary directory.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;

use rstest::rstest;
use tempfile::TempDir;

use super::testing::mode_of;
use super::*;

fn tempdir() -> TempDir {
    tempfile::tempdir().expect("a temporary directory")
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).expect("readable")
}

#[rstest]
// `None`: not empty; else the error's kind.
#[case::missing("missing", Ok(()))]
#[case::empty("empty", Ok(()))]
#[case::holding_a_directory("full", Err(None))]
#[case::a_file("file", Err(Some(io::ErrorKind::NotADirectory)))]
fn a_directory_is_refused_if_it_holds_anything_or_cannot_be_read_and_a_missing_one_is_empty(
    #[case] name: &str,
    #[case] expected: Result<(), Option<io::ErrorKind>>,
) {
    let dir = tempdir();
    let (empty, full, file) = (
        dir.path().join("empty"),
        dir.path().join("full"),
        dir.path().join("file"),
    );
    fs::create_dir(&empty).expect("an empty directory");
    fs::create_dir_all(full.join("inside")).expect("a directory with one inside");
    fs::write(&file, "").expect("a file");
    let refused = refuse_non_empty(&dir.path().join(name)).map_err(|refused| match refused {
        Refused::NotEmpty => None,
        Refused::Unreadable(e) => Some(e.kind()),
    });
    assert_eq!(refused, expected);
}

#[test]
fn a_new_file_holds_its_bytes_and_is_never_made_over_one_that_is_there() {
    let dir = tempdir();
    let path = dir.path().join("new");
    create_new_with(&path, b"first", FileMode::STD).expect("made");
    assert_eq!(read(&path), b"first");
    assert_eq!(
        create_new_with(&path, b"second", FileMode::STD).map_err(|e| e.kind()),
        Err(io::ErrorKind::AlreadyExists)
    );
    assert_eq!(read(&path), b"first", "left as it was");
}

#[test]
fn a_file_gets_its_exact_mode_whatever_the_umask() {
    let dir = tempdir();
    // Group and other may write: bits a umask usually clears, which only `Exactly` sets again.
    let exact = dir.path().join("exact");
    create_new_with(&exact, b"", FileMode::Exactly(0o666)).expect("made");
    assert_eq!(mode_of(&exact), 0o666);
}

#[rstest]
#[case::umasked(0o600)]
#[case::std(STD_MODE)]
fn a_file_gets_its_mode_less_the_umask(#[case] bits: u32) {
    let dir = tempdir();
    let path = dir.path().join("file");
    create_new_with(&path, b"", FileMode::Umasked(bits)).expect("made");
    assert_eq!(mode_of(&path) & !bits, 0, "no bit beyond {bits:o}");
}

#[rstest]
#[case::synced(Durability::Synced)]
#[case::unsynced(Durability::Unsynced)]
fn a_replaced_file_holds_the_new_bytes_and_nothing_stays_staged(#[case] durability: Durability) {
    let dir = tempdir();
    let (path, staged) = (dir.path().join("file"), dir.path().join("file.new"));
    replace(&path, &staged, b"first", durability, FileMode::STD).expect("made");
    // A killed run's half-written file at the staged name is written over, not added to.
    fs::write(&staged, "half of a longer text").expect("half written");
    replace(&path, &staged, b"second", durability, FileMode::STD).expect("replaced");
    assert_eq!(read(&path), b"second");
    assert!(!staged.exists(), "renamed into place");
}

#[test]
fn a_replaced_file_gets_its_mode() {
    let dir = tempdir();
    let (path, staged) = (dir.path().join("file"), dir.path().join("file.new"));
    replace(
        &path,
        &staged,
        b"",
        Durability::Synced,
        FileMode::Exactly(0o640),
    )
    .expect("made");
    assert_eq!(mode_of(&path), 0o640);
}

#[test]
fn a_replace_that_fails_says_its_step_and_leaves_the_file_and_what_it_staged() {
    let dir = tempdir();
    let path = dir.path().join("file");
    fs::write(&path, "old").expect("the old file");
    let unstaged = replace(
        &path,
        &dir.path().join("missing/file.new"),
        b"new",
        Durability::Synced,
        FileMode::STD,
    );
    assert!(
        matches!(&unstaged, Err(ReplaceError::Stage(e)) if e.kind() == io::ErrorKind::NotFound),
        "{unstaged:?}"
    );
    assert_eq!(read(&path), b"old");

    // A directory that is not empty where the file goes: the rename fails, whoever runs the test.
    let taken = dir.path().join("taken");
    fs::create_dir_all(taken.join("inside")).expect("in the way");
    let staged = dir.path().join("taken.new");
    let unrenamed = replace(&taken, &staged, b"new", Durability::Synced, FileMode::STD);
    let Err(error @ ReplaceError::Rename(_)) = unrenamed else {
        panic!("renamed over a directory: {unrenamed:?}");
    };
    assert_ne!(error.into_source().kind(), io::ErrorKind::NotFound);
    assert_eq!(
        read(&staged),
        b"new",
        "the caller removes it, or finds it later"
    );
    assert!(taken.join("inside").exists());
}

#[test]
fn a_file_or_a_directory_is_removed_if_it_is_there_and_says_whether_it_was() {
    let dir = tempdir();
    let (file, tree) = (dir.path().join("file"), dir.path().join("tree"));
    fs::write(&file, "").expect("a file");
    fs::create_dir_all(tree.join("a/b")).expect("a tree");
    fs::write(tree.join("a/b/c"), "").expect("a file in the tree");
    assert!(remove_if_there(&file).expect("removed"));
    assert!(remove_all_if_there(&tree).expect("removed"));
    assert!(!file.exists() && !tree.exists());
    assert!(!remove_if_there(&file).expect("nothing to remove"));
    assert!(!remove_all_if_there(&tree).expect("nothing to remove"));
}

#[test]
fn a_removal_that_fails_with_something_there_is_an_error() {
    let dir = tempdir();
    let (inner, file) = (dir.path().join("dir"), dir.path().join("file"));
    fs::create_dir(&inner).expect("a directory");
    fs::write(&file, "").expect("a file");
    assert_eq!(
        remove_if_there(&inner).map_err(|e| e.kind()),
        Err(io::ErrorKind::IsADirectory)
    );
    assert_eq!(
        remove_all_if_there(&file.join("below")).map_err(|e| e.kind()),
        Err(io::ErrorKind::NotADirectory)
    );
    assert!(inner.exists() && file.exists());
}

#[test]
fn a_directory_lists_the_names_it_parses_sorted_and_a_missing_one_none() {
    let dir = tempdir();
    let listed = dir.path().join("listed");
    let parse = |name: &str| name.parse::<u8>().ok();
    assert_eq!(
        list_names(&listed, parse).expect("none yet"),
        Vec::<u8>::new()
    );
    fs::create_dir(&listed).expect("the directory");
    for name in ["12", "3", "probe", "40.conf", "200"] {
        fs::write(listed.join(name), "").expect("a file");
    }
    fs::create_dir(listed.join("7")).expect("a directory in it");
    fs::write(listed.join(OsStr::from_bytes(b"4\xff")), "").expect("a name that is not UTF-8");
    assert_eq!(list_names(&listed, parse).expect("listed"), [3, 7, 12, 200]);
    let file = listed.join("12");
    assert_eq!(
        list_names(&file, parse).map_err(|e| e.kind()),
        Err(io::ErrorKind::NotADirectory)
    );
}

/// The error of work in [`blocking`].
#[derive(Debug)]
enum Failed {
    /// The work's own.
    Work,
    /// Its task's.
    Task(JoinError),
}

impl From<JoinError> for Failed {
    fn from(e: JoinError) -> Self {
        Self::Task(e)
    }
}

#[tokio::test]
async fn blocking_work_runs_off_the_callers_thread_and_its_panic_is_its_tasks_error() {
    let caller = std::thread::current().id();
    let worker = blocking(|| Ok::<_, Failed>(std::thread::current().id()))
        .await
        .expect("ran");
    assert_ne!(worker, caller);
    let failed = blocking(|| Err::<(), _>(Failed::Work)).await;
    assert!(matches!(failed, Err(Failed::Work)), "{failed:?}");
    let panicked = blocking(|| -> Result<(), Failed> { panic!("the work panicked") }).await;
    assert!(
        matches!(&panicked, Err(Failed::Task(e)) if e.is_panic()),
        "{panicked:?}"
    );
}
