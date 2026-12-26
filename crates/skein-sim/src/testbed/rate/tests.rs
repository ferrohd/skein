// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the rates' text in the metrics' files.

use rstest::rstest;

use super::*;

#[rstest]
#[case::none(0, "0.000")]
#[case::one_kbps(1, "0.001")]
#[case::half_a_mbps(500, "0.500")]
#[case::a_throughput(61_616, "61.616")]
#[case::the_largest(u32::MAX, "4294967.295")]
fn a_throughput_is_written_in_mbps_to_the_kbps_and_reads_back_as_written(
    #[case] kbps: u32,
    #[case] text: &str,
) {
    let written = Throughput::from_kbps(kbps).mbps();
    assert_eq!(written.to_string(), text);
    assert_eq!(text.parse(), Ok(written), "read back");
}

#[rstest]
#[case::none(0, "0.0")]
#[case::a_hundred_kbps(1, "0.1")]
#[case::a_bitrate(1440, "144.0")]
#[case::the_largest(u32::MAX, "429496729.5")]
fn a_bitrate_is_written_in_mbps_to_the_100_kbps_and_reads_back_as_written(
    #[case] units: u32,
    #[case] text: &str,
) {
    let written = Bitrate::from_100kbps(units).mbps();
    assert_eq!(written.to_string(), text);
    assert_eq!(text.parse(), Ok(written), "read back");
}
