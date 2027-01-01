# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""The beacons each radio of a run sent in a window, as a sim VM test counts them from the run's airtime.csv (ADR-112),
and the counts its beacon interval allows: hwsim beacons each TBTT once, also when mesh synchronisation sets the TSF
back (Skein's patch 0004, ADR-174, #287).

The VM tests load it with runpy from params["beacons"], as node_state.py.
"""

import math
from collections import Counter

# The beacon interval, 200 TU of 1024 us (04 §4.1).
INTERVAL_US = 200 * 1024


def counts(table: list[dict[str, str]], window: tuple[float, float]) -> Counter[tuple[str, str]]:
    """Each node's beacons on each band in window, [start, end) in seconds of the run, from airtime.csv's rows."""
    sent: Counter[tuple[str, str]] = Counter()
    for row in table:
        if row["category"] == "beacon" and window[0] <= float(row["t_s"]) < window[1]:
            sent[(row["node"], row["band"])] += int(row["frames"])
    return sent


def allowed(window: tuple[float, float]) -> range:
    """The counts of a radio that beacons every INTERVAL_US in window: its whole intervals or one more, and one more or
    one fewer for a beacon the medium delayed across either end of the window, by less than an interval (airtime.csv
    counts a frame in the second it started on the medium). A TBTT beaconed twice adds one beacon to its interval."""
    intervals = (window[1] - window[0]) * 1_000_000 / INTERVAL_US
    return range(math.floor(intervals) - 1, math.ceil(intervals) + 2)
