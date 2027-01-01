// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the talkgroups and their RTP and RTCP, against 04 §9.

use rstest::rstest;

use super::*;
use crate::testing::talkgroup;

/// `port` of `group`.
fn at(group: [u8; 4], port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::from(group), port)
}

#[rstest]
#[case::the_first(1, at([239, 73, 16, 1], 40002), at([239, 73, 16, 1], 40003))]
#[case::talkgroup_7(7, at([239, 73, 16, 7], 40014), at([239, 73, 16, 7], 40015))]
#[case::the_last(16, at([239, 73, 16, 16], 40032), at([239, 73, 16, 16], 40033))]
fn talkgroup_n_sends_rtp_to_port_40000_plus_2n_and_rtcp_to_the_next(
    #[case] number: u8,
    #[case] rtp: SocketAddrV4,
    #[case] rtcp: SocketAddrV4,
) {
    let tg = talkgroup(number);
    assert_eq!((tg.rtp(), tg.rtcp()), (rtp, rtcp));
}

#[rstest]
#[case::negative(-1, false)]
#[case::zero(0, false)]
#[case::the_first(1, true)]
#[case::the_last(16, true)]
#[case::just_above(17, false)]
#[case::beyond_a_byte(257, false)]
fn a_talkgroup_is_1_to_16(#[case] n: i64, #[case] valid: bool) {
    assert_eq!(
        Talkgroup::try_from(n).map(Talkgroup::get).ok(),
        valid.then(|| u8::try_from(n).expect("small"))
    );
}

/// `new` checks the range in a `const fn`, and `TryFrom` takes what `new` takes of the integers of
/// the type's width: the plan's values, through either.
#[test]
fn a_byte_is_a_talkgroup_through_new_and_try_from_exactly_when_in_range() {
    for n in 0..=u8::MAX {
        assert_eq!(
            Talkgroup::new(n).map(Talkgroup::get),
            (1..=16).contains(&n).then_some(n),
            "{n}"
        );
        assert_eq!(
            Talkgroup::try_from(i64::from(n)).ok(),
            Talkgroup::new(n),
            "{n}"
        );
    }
}

#[rstest]
#[case::a_talkgroup(Talkgroup::try_from(3).map(|t| t.to_string()), Ok("TG3"))]
#[case::above_16(Talkgroup::try_from(17).map(|t| t.to_string()), Err("a talkgroup is 1–16, got 17"))]
#[case::larger_than_a_byte(
    Talkgroup::try_from(259).map(|t| t.to_string()),
    Err("a talkgroup is 1–16, got 259")
)]
#[case::negative(Talkgroup::try_from(-1).map(|t| t.to_string()), Err("a talkgroup is 1–16, got -1"))]
fn a_talkgroup_prints_as_tg_n_or_says_its_bounds(
    #[case] shown: Result<String, TalkgroupError>,
    #[case] expected: Result<&str, &str>,
) {
    assert_eq!(
        shown.map_err(|e| e.to_string()),
        expected.map(str::to_owned).map_err(str::to_owned)
    );
}

#[test]
fn a_talkgroup_is_read_as_an_integer_and_refused_out_of_range() {
    assert_eq!(
        serde_json::from_str::<Talkgroup>("3").ok(),
        Some(talkgroup(3))
    );
    assert_eq!(
        serde_json::from_str::<Talkgroup>("17").map_err(|e| e.to_string()),
        Err("a talkgroup is 1–16, got 17".to_owned())
    );
}

#[test]
fn an_absent_talkgroup_takes_no_more_room_than_one() {
    assert_eq!(size_of::<Option<Talkgroup>>(), 1);
}
