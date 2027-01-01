// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use rstest::rstest;

use super::*;

#[rstest]
#[case::a_daemons_status("/status")]
#[case::radiods_apply("/apply")]
#[case::nested("/nodes/7")]
#[case::every_other_path_character("/a-b.c_d~e!f$g&h'i(j)k*l+m,n;o=p:q@r")]
#[case::the_root("/")]
fn a_route_is_accepted(#[case] path: &'static str) {
    assert_eq!(ApiPath::try_from(path).map(ApiPath::as_str), Ok(path));
}

#[rstest]
#[case::empty("")]
#[case::no_leading_slash("status")]
#[case::a_query("/status?full")]
#[case::a_fragment("/status#top")]
#[case::an_escape("/st%61tus")]
#[case::a_space("/sta tus")]
#[case::non_ascii("/stätus")]
fn a_text_that_is_no_route_is_refused(#[case] path: &'static str) {
    assert_eq!(ApiPath::try_from(path), Err(NotARoute { path }));
}

#[test]
#[should_panic(expected = "a route is `/` and RFC 3986 path characters")]
fn a_route_made_at_run_time_without_its_slash_panics() {
    let path = String::from("status").leak();
    let _route = ApiPath::new(path);
}
