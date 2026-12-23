# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-airtime (S2.12a; 08 §2.6, §4, ADR-112): skein-sim accounts each frame's airtime from wmediumd's frame
records into the run's metrics/airtime.csv and channel.csv.

Nodes 1 and 4 stand 100 m apart, idle. In seconds 90 to 110 of the run, once mesh5 has joined after its CAC, each node
on each band:
- beacons at least as often as its 200-TU interval gives (04 §4.1): 97 beacons in 20 s, and up to a quarter more
  (#287). Beacons are group-addressed,
  so they go at the mesh's multicast rate, 24 Mb/s (04 §4.1), and each one's airtime is its TXTIME with its FCS,
  worked out here;
- sends batman-adv's broadcasts as group data, once each, an ELP each ELP interval and an OGM each OGM interval as the
  node runs them (`batctl`: the static mesh runs batman's defaults until radiod sets the profile's, S3);
- sends its ELP probes to its idle neighbour as unicast data, two each ELP interval, 262 bytes each: the 200-byte
  probe in its 802.11, mesh and CCMP headers.
Each band's busy time each second is the sum of its frames' airtime, its share exact to the µs; nothing is missed, and
no record problem or TXTIME other than wmediumd's is logged.

params: scenario (the run, held until the test stops it).
"""

import csv
import math
import shlex
from collections import defaultdict
from datetime import timedelta

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-airtime"
NODES = (1, 4)
BANDS = ("mesh24", "mesh5")
# Seconds of the run checked: mesh5 joins at about 55 s, after its CAC.
FIRST, END = 90, 110
SECONDS = END - FIRST
# The beacon interval, 200 TU of 1024 us (04 §4.1).
BEACON_INTERVAL_US = 200 * 1024
# The multicast rate, 24 Mb/s (04 §4.1): 96 data bits an OFDM symbol (Table 17-4).
MULTICAST_BITS_PER_SYMBOL = 96
# An ELP probe's frame: the 200-byte probe (BATADV_ELP_MIN_PROBE_SIZE, after its Ethernet header) in the 4-address
# header, QoS control, mesh control, LLC/SNAP, CCMP header and MIC: 200 + 30 + 2 + 6 + 8 + 8 + 8.
PROBE_BYTES = 262
# batman V sends two probes to each neighbour each ELP interval (BATADV_ELP_PROBES_PER_NODE).
PROBES = 2


def in_container(node: int, command: str) -> str:
    return f"nixos-container run skein-{node} -- /run/current-system/sw/bin/sh -c " + shlex.quote(
        f"PATH=/run/current-system/sw/bin; {command}"
    )


def rows(path: str) -> list[dict[str, str]]:
    return list(csv.DictReader(machine.succeed(f"cat {path}").splitlines()))


def ofdm_txtime(length: int, bits_per_symbol: int, band: str) -> int:
    """TXTIME of an OFDM PPDU of length bytes (17.4.3): 20 us, the 4-us symbols of SERVICE, data and tail, and on
    2.4 GHz the 6-us signal extension (18.3.2.4)."""
    return 20 + 4 * math.ceil((16 + 8 * length + 6) / bits_per_symbol) + (6 if band == "mesh24" else 0)


def window(table: list[dict[str, str]]) -> list[dict[str, str]]:
    return [row for row in table if FIRST <= float(row["t_s"]) < END]


machine.wait_for_unit("multi-user.target")

with subtest("a run of two idle nodes starts, and its airtime files fill each second"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    (run,) = machine.succeed(f"ls {RUNS}").split()
    metrics = f"{RUNS}/{run}/metrics"
    # Second END - 1 is written 2 s after it ends.
    machine.wait_until_succeeds(
        f"awk -F, 'NR > 1 && $1 >= {END}' {metrics}/channel.csv | grep -q .", timeout=timedelta(seconds=240)
    )
    airtime = window(rows(f"{metrics}/airtime.csv"))
    channels = rows(f"{metrics}/channel.csv")
    totals: dict[tuple[str, str, str], dict[str, int]] = defaultdict(lambda: defaultdict(int))
    for row in airtime:
        for column in ("frames", "tries", "bytes", "airtime_us"):
            totals[(row["node"], row["band"], row["category"])][column] += int(row[column])
    for key, total in sorted(totals.items()):
        machine.log(f"seconds {FIRST}-{END}: {key}: {dict(total)}")

with subtest("beacons: at least every 200 TU, each at 24 Mb/s for the airtime of its length"):
    least = SECONDS * 1_000_000 // BEACON_INTERVAL_US
    for node in NODES:
        for band in BANDS:
            beacons = totals[(str(node), band, "beacon")]
            assert beacons["frames"] >= least and beacons["tries"] == beacons["frames"], (node, band, dict(beacons))
    for row in airtime:
        if row["category"] != "beacon":
            continue
        frames, length = int(row["frames"]), int(row["bytes"]) // int(row["frames"])
        assert int(row["bytes"]) == frames * length, row
        # The frame and its FCS; no ACK to a group.
        each = ofdm_txtime(length + 4, MULTICAST_BITS_PER_SYMBOL, row["band"])
        assert int(row["airtime_us"]) == frames * each, (row, each)

with subtest("batman-adv: its broadcasts as group data, its ELP probes to the idle neighbour as unicast data"):
    orig_ms = {node: int(machine.succeed(in_container(node, "batctl meshif bat0 orig_interval"))) for node in NODES}
    for node in NODES:
        for band in BANDS:
            elp_ms = int(machine.succeed(in_container(node, f"batctl hardif {band} elp_interval")))
            group = totals[(str(node), band, "group-data")]
            expected = SECONDS * 1000 // elp_ms + SECONDS * 1000 // orig_ms[node]
            assert abs(group["frames"] - expected) <= 3 and group["tries"] == group["frames"], (
                node,
                band,
                expected,
                dict(group),
            )
            probes = totals[(str(node), band, "unicast-data")]
            expected = PROBES * SECONDS * 1000 // elp_ms
            assert abs(probes["frames"] - expected) <= 4, (node, band, expected, dict(probes))
            assert probes["bytes"] == probes["frames"] * PROBE_BYTES, (node, band, dict(probes))

with subtest("channel.csv: each band's busy time is its frames' airtime, exact, and nothing is missed"):
    busy: dict[tuple[str, str], int] = defaultdict(int)
    for row in airtime:
        busy[(row["t_s"], row["band"])] += int(row["airtime_us"])
    checked = window(channels)
    assert len(checked) == SECONDS * len(BANDS), len(checked)
    for row in checked:
        us = busy[(row["t_s"], row["band"])]
        assert int(row["busy_us"]) == us and row["busy_pct"] == f"{us // 10000}.{us % 10000:04}", (row, us)
    assert all(row["missed"] == "0" for row in channels), [row for row in channels if row["missed"] != "0"]

with subtest("stopping the run writes the rest; no record had a problem, no TXTIME was other than wmediumd's"):
    machine.succeed(f"systemctl stop {UNIT}")
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert "stopped; testbed removed" in journal, journal
    assert "airtime records with problems" not in journal, journal
    assert not machine.succeed("ls /run/wmediumd/frames.sock 2>/dev/null || true").strip()
