// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the run's clock and the recorders' ticks.

use skein_common::testing::secs;

use super::*;

#[tokio::test(start_paused = true)]
async fn a_late_tick_puts_the_next_off_by_as_much() {
    let start = Instant::now();
    let mut ticks = ticks(start + secs(1.0), secs(1.0));
    tokio::time::sleep(secs(2.5)).await;
    assert_eq!(
        ticks.tick().await,
        start + secs(1.0),
        "the late tick, at once"
    );
    assert_eq!(since(start), secs(2.5));
    ticks.tick().await;
    assert_eq!(since(start), secs(3.5), "a period after the late one");
}
