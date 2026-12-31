// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the mesh passphrase: its file's content, its secrecy, and its file's read.

use std::path::Path;

use rstest::rstest;

use super::*;

#[test]
fn passphrase_file_loses_exactly_one_trailing_newline() {
    let read = |content: &[u8]| {
        Passphrase::from_file_content(content).map(|p| p.expose_secret().to_owned())
    };
    assert_eq!(read(b"correct horse"), Ok("correct horse".to_owned()));
    assert_eq!(read(b"correct horse\n"), Ok("correct horse".to_owned()));
    assert_eq!(read(b"correct horse\r\n"), Ok("correct horse".to_owned()));
    assert_eq!(read(b" spaced  "), Ok(" spaced  ".to_owned()));
    assert_eq!(
        read(b"correct horse\n\n"),
        Err(PassphraseError::NotPrintableAscii)
    );
    assert_eq!(read(b"short"), Err(PassphraseError::WrongLength(5)));
    assert_eq!(read(&[b'a'; 64]), Err(PassphraseError::WrongLength(64)));
    assert_eq!(
        read("pässphrase".as_bytes()),
        Err(PassphraseError::NotPrintableAscii)
    );
}

#[test]
fn passphrase_debug_output_hides_the_secret() {
    let p = Passphrase::from_file_content(b"correct horse").expect("valid");
    assert_eq!(format!("{p:?}"), "Passphrase(<redacted>)");
}

#[rstest]
#[case::the_same_text(b"correct horse", b"correct horse\n", true)]
#[case::another_text(b"correct horse", b"correct mouse", false)]
#[case::a_longer_text(b"correct horse", b"correct horses", false)]
#[case::a_different_case(b"correct horse", b"Correct horse", false)]
fn passphrases_are_the_same_when_their_texts_are(
    #[case] a: &[u8],
    #[case] b: &[u8],
    #[case] same: bool,
) {
    let read = |content| Passphrase::from_file_content(content).expect("valid");
    let (a, b) = (read(a), read(b));
    assert_eq!((a.is_same_as(&b), b.is_same_as(&a)), (same, same));
    assert!(a.is_same_as(&a));
}

#[test]
fn a_passphrase_is_wiped_as_it_is_dropped() {
    let mut p = Passphrase::from_file_content(b"correct horse\n").expect("valid");
    assert_eq!(
        p.0.capacity(),
        "correct horse".len(),
        "filled without growing"
    );
    p.wipe();
    assert_eq!(p.expose_secret(), "");
}

/// A passphrase is never copied: it is not `Clone`. This does not compile if it is: both
/// impls would apply.
const _: () = {
    trait AmbiguousIfClone<A> {
        const NEVER_COPIED: () = ();
    }
    impl<T> AmbiguousIfClone<()> for T {}
    impl<T: Clone> AmbiguousIfClone<u8> for T {}
    let () = <Passphrase as AmbiguousIfClone<_>>::NEVER_COPIED;
};

#[test]
fn the_file_is_read_as_it_is_none_is_no_file_and_any_other_failure_an_error() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    let path = dir.join("mesh-passphrase");
    let read_back = |path: &Path| {
        read(path)
            .map(|content| content.map(|bytes| bytes.to_vec()))
            .map_err(|e| e.kind())
    };
    assert_eq!(read_back(&path), Ok(None), "no file: a fresh node");
    std::fs::write(&path, "correct horse\n").expect("write");
    assert_eq!(
        read_back(&path),
        Ok(Some(b"correct horse\n".to_vec())),
        "the content, newline and all"
    );
    assert_eq!(read_back(dir), Err(io::ErrorKind::IsADirectory));
}
