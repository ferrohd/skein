// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the rates' text in the metrics' files.

use super::*;

#[test]
fn a_throughput_is_written_in_mbps_to_the_kbps_and_reads_back_as_written() {
    for (kbps, text) in [
        (0, "0.000"),
        (1, "0.001"),
        (500, "0.500"),
        (61_616, "61.616"),
        (u32::MAX, "4294967.295"),
    ] {
        let written = Throughput::from_kbps(kbps).mbps();
        assert_eq!(written.to_string(), text, "{kbps} kbit/s");
        assert_eq!(text.parse(), Ok(written), "{text} read back");
    }
}

#[test]
fn a_bitrate_is_written_in_mbps_to_the_100_kbps_and_reads_back_as_written() {
    for (units, text) in [
        (0, "0.0"),
        (1, "0.1"),
        (1440, "144.0"),
        (u32::MAX, "429496729.5"),
    ] {
        let written = Bitrate::from_100kbps(units).mbps();
        assert_eq!(written.to_string(), text, "{units} × 100 kbit/s");
        assert_eq!(text.parse(), Ok(written), "{text} read back");
    }
}
