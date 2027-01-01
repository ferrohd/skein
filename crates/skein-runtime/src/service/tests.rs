// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt as _;

use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::*;

/// The longest path a socket address holds: `sun_path`'s 108 bytes, less the final NUL.
const LONGEST: usize = 107;

/// An absolute path of `len` bytes.
fn path_of(len: usize) -> PathBuf {
    let name = "s".repeat(len.saturating_sub(1));
    PathBuf::from(format!("/{name}"))
}

#[test]
fn services_print_as_their_socket_names_and_parse_back() {
    assert_text_forms::<Service>(&[
        "radiod", "linkd", "gossipd", "pttd", "videod", "cotd", "eudd",
    ]);
}

#[test]
fn socket_path_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<SocketPathErrorKind>(&[
        "relative-socket-path",
        "unaddressable-socket-path",
    ]);
}

#[test]
fn a_services_socket_is_under_run_skein() {
    assert_eq!(
        Service::Radiod.socket_path().as_path(),
        Path::new("/run/skein/radiod.sock")
    );
}

#[test]
fn every_services_socket_is_a_socket_path() {
    for &service in Service::VARIANTS {
        let path = service.socket_path().as_path().to_owned();
        assert!(SocketPath::try_from(path).is_ok(), "{service}");
    }
}

#[rstest]
#[case::the_longest(path_of(LONGEST))]
#[case::a_temporary_directorys("/tmp/.tmpAbC123/radiod.sock".into())]
fn an_absolute_short_path_is_a_socket_path(#[case] path: PathBuf) {
    assert_eq!(
        SocketPath::try_from(path.clone())
            .map(|socket| socket.as_path().to_owned())
            .map_err(|e| e.kind()),
        Ok(path)
    );
}

#[rstest]
#[case::relative("radiod.sock".into(), SocketPathErrorKind::Relative)]
#[case::one_byte_too_long(path_of(LONGEST + 1), SocketPathErrorKind::Unaddressable)]
#[case::a_nul_byte(
    PathBuf::from(OsStr::from_bytes(b"/run/skein/radi\0d.sock")),
    SocketPathErrorKind::Unaddressable
)]
fn a_path_that_no_socket_can_have_is_refused(
    #[case] path: PathBuf,
    #[case] kind: SocketPathErrorKind,
) {
    assert_eq!(SocketPath::try_from(path).map_err(|e| e.kind()), Err(kind));
}
