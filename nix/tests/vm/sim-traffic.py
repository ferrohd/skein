# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-traffic (S2.10a, S2.13a; 08 §2.4, §2.6, §4, ADR-110, ADR-127): skein-sim runs a scenario's flows
between the EUDs of nodes 1 and 4, in skein-sim itself, and writes what each measured into the run's directory:
- each EUD has the first address of its node's pool, 10.73.N.100/16 (04 §9), until DHCP (S3.11);
- the run's directory holds the scenario as run, its record and a CSV file per measured flow; the video flow is a
  placeholder until A3, logged and without a file;
- reroute, a probe from 1 to 4 from 40 s to 100 s: 50 datagrams a second, each with a row; the cut of the link from
  75 s to 85 s shows as a gap of at least the cut in its arrivals, which resume after the restore;
- nothing is lost before the medium (ADR-129): wmediumd's netlink socket drops no message, and hwsim hands it every
  frame of every radio (d_tx_failed);
- download, TCP bulk from 4 to 1 from 40 s to 70 s: it connects, carries bytes each second, and closes with its window;
- upload, UDP bulk from 1 to 4 from 40 s to 60 s: 2 Mb/s in 1200-B datagrams, most received while the download fills
  the link the other way;
- the run ends by itself at 110 s and judges its asserts into its report/asserts.csv, each value as this script works
  it out from the flows' files on its own (delivered, the 95th percentile of the delay, the reroute and the longest
  gap); the one built to fail makes skein-sim exit 1, and `skein-sim assess` judges the run again, as it did, or with
  the asserts of a scenario without that one, which all hold.

params: scenario (the run, which ends by itself), holding (the same without the assert built to fail).
"""

import csv
import itertools
import math
import re
import shlex
import statistics
from datetime import timedelta

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-traffic"
# The probe's rate (T3) and window, and the cut (sim-traffic.nix).
PROBE_PER_SECOND = 50
PROBE_START, PROBE_END = 40.0, 100.0
CUT, RESTORE = 75.0, 85.0
# Exit statuses (ADR-127): an assert did not hold, the command failed.
BROKEN, FAILED = 1, 2
# NETLINK_GENERIC (include/uapi/linux/netlink.h): the protocol of wmediumd's socket to hwsim, /proc/net/netlink's Eth.
NETLINK_GENERIC = "16"


def logged(pattern: str) -> None:
    """Waits until skein-sim's journal has a line matching the extended regex `pattern`."""
    machine.wait_until_succeeds(
        f"journalctl -u {UNIT} -o cat | grep -qE {shlex.quote(pattern)}", timeout=timedelta(seconds=180)
    )


def rows(path: str) -> list[dict[str, str]]:
    return list(csv.DictReader(machine.succeed(f"cat {path}").splitlines()))


def times(table: list[dict[str, str]], event: str) -> list[float]:
    return [float(row["t_s"]) for row in table if row["event"] == event]


def nearest_rank(values: list[float], percent: int) -> float:
    """The nearest-rank percentile: the ceil(N·n/100)-th smallest of n values."""
    ordered = sorted(values)
    return ordered[max(1, -(-percent * len(ordered) // 100)) - 1]


def judged(path: str) -> dict[tuple[str, str], dict[str, str]]:
    """asserts.csv's rows by assert and threshold."""
    return {(r["assert"], r["threshold"]): r for r in rows(path)}


def close(reported: str, worked_out: float) -> bool:
    """Whether a value of the report is the one worked out here: the same sums in another order of rounding."""
    return math.isclose(float(reported), worked_out, rel_tol=0, abs_tol=1e-9)


def lost_before_the_medium() -> dict[str, int]:
    """What never reached the medium (ADR-129): the messages wmediumd's socket to hwsim dropped (/proc/net/netlink's
    Drops), and each radio's frames hwsim could not hand wmediumd (ethtool's d_tx_failed), by node and interface."""
    pid = machine.succeed("systemctl show -p MainPID --value wmediumd").strip()
    sockets = set(re.findall(r"socket:\[(\d+)\]", machine.succeed(f"ls -l /proc/{pid}/fd")))
    # sk Eth Pid Groups Rmem Wmem Dump Locks Drops Inode
    table = [line.split() for line in machine.succeed("cat /proc/net/netlink").splitlines()[1:]]
    (drops,) = [int(c[8]) for c in table if c[1] == NETLINK_GENERIC and c[9] in sockets]
    lost = {"wmediumd": drops}
    for node in (1, 4):
        radios = machine.succeed(
            f"ip netns exec skein-{node} sh -c 'for d in /sys/class/net/*/phy80211; do basename ${{d%/phy80211}}; done'"
        ).split()
        assert sorted(radios) == ["mesh24", "mesh5"], (node, radios)
        for radio in radios:
            stats = machine.succeed(f"ip netns exec skein-{node} ethtool -S {radio}")
            (failed,) = re.findall(r"^\s*d_tx_failed: (\d+)$", stats, re.MULTILINE)
            lost[f"{node}/{radio}"] = int(failed)
    return lost


machine.wait_for_unit("multi-user.target")

with subtest("a run with flows starts, and each EUD has the first address of its node's pool"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(f"journalctl -u {UNIT} -o cat | grep -q 'testbed up'", timeout=timedelta(seconds=180))
    for node in (1, 4):
        addresses = machine.succeed(f"ip -n skein-{node}-eud -4 -o address show dev eth0")
        assert f"inet 10.73.{node}.100/16" in addresses, addresses

with subtest("the run's directory holds the scenario, the run's record and a file per measured flow"):
    (run,) = machine.succeed(f"ls {RUNS}").split()
    assert re.fullmatch(r"\d{8}T\d{6}\.\d{3}Z", run), run
    run = f"{RUNS}/{run}"
    machine.succeed(f"cmp {params['scenario']} {run}/scenario.toml")
    record = machine.succeed(f"cat {run}/run.toml")
    assert 'scenario = "sim-traffic"' in record and "nodes = 2" in record, record
    assert re.search(r'^start = "\d{4}-\d\d-\d\dT[\d:.]+Z"$', record, re.MULTILINE), record
    assert "ending" not in record, record
    flows = sorted(machine.succeed(f"ls {run}/flows").split())
    assert flows == ["download.csv", "reroute.csv", "upload.csv"], flows

with subtest("the video flow is a placeholder until A3"):
    logged(r"traffic placeholder.*flow=video-source-4.*until=A3")

with subtest("reroute: 50 datagrams a second, and the cut from 75 s to 85 s is a gap in their arrivals"):
    logged(r"window closed flow=reroute")
    # The rows are written out each second.
    machine.sleep(2)
    probe = rows(f"{run}/flows/reroute.csv")
    sent = times(probe, "sent")
    assert len(sent) == (PROBE_END - PROBE_START) * PROBE_PER_SECOND, len(sent)
    assert PROBE_START <= sent[0] < PROBE_START + 0.1 and sent[-1] < PROBE_END, (sent[0], sent[-1])
    arrivals = times(probe, "received")
    before = [t for t in arrivals if t < CUT]
    assert len(before) >= 0.95 * (CUT - PROBE_START) * PROBE_PER_SECOND, len(before)
    gap, at = max((b - a, a) for a, b in itertools.pairwise(arrivals))
    assert CUT - 1 <= at <= CUT + 1 and RESTORE - CUT <= gap <= RESTORE - CUT + 15, (gap, at)
    assert arrivals[-1] > RESTORE + 5, arrivals[-1]
    delays = [float(r["t_s"]) - float(r["sent_s"]) for r in probe if r["event"] == "received"]
    assert 0 <= statistics.median(delays) < 0.1, statistics.median(delays)
    machine.log(f"reroute: {len(sent)} sent, {len(arrivals)} received, longest gap {gap:.3f} s from {at:.3f} s")

with subtest("nothing is lost before the medium: wmediumd's socket drops nothing, and hwsim hands it every frame"):
    # While the testbed is up (until 110 s), after every flow. Each counter starts at 0 with the run's wmediumd and
    # radios (ADR-096), so it holds what the run lost so far.
    lost = lost_before_the_medium()
    assert set(lost.values()) == {0}, lost
    machine.log(f"lost before the medium: {lost}")

with subtest("download: TCP from 4 to 1 connects, carries bytes each second, and closes with its window"):
    stream = rows(f"{run}/flows/download.csv")
    connected = times(stream, "connected")
    assert connected and 40 <= connected[0] <= 50, connected
    seconds = [(float(r["t_s"]), int(r["bytes"])) for r in stream if r["event"] == "received"]
    carrying = [t for t, b in seconds if b > 0 and t <= 70.5]
    assert len(carrying) >= 15, seconds
    closed = [(float(r["t_s"]), r["reason"]) for r in stream if r["event"] == "closed"]
    assert closed[-1][1] == "flow-ended" and 69.9 <= closed[-1][0] <= 70.5, closed
    machine.log(f"download: {sum(b for _, b in seconds)} B in {len(carrying)} s")

with subtest("upload: UDP from 1 to 4 at 2 Mb/s in 1200-B datagrams, most received"):
    datagrams = rows(f"{run}/flows/upload.csv")
    sent = [r for r in datagrams if r["event"] == "sent"]
    # 2 Mb/s in 9600-bit datagrams for 20 s: 4166.7.
    assert abs(len(sent) - 4167) <= 2, len(sent)
    assert {r["bytes"] for r in sent} == {"1200"}
    received = [r for r in datagrams if r["event"] == "received"]
    # The download fills the same link the other way from 40 s to 60 s: 5 % of the datagrams were lost to it here.
    assert len(received) >= 0.8 * len(sent), (len(received), len(sent))
    machine.log(f"upload: {len(sent)} sent, {len(received)} received")


with subtest("the run ends by itself, removes its testbed, records its ending and judges its asserts"):
    machine.wait_until_succeeds(
        f"systemctl show -p ActiveState --value {UNIT} | grep -qx failed", timeout=timedelta(seconds=120)
    )
    status = machine.succeed(f"systemctl show -p ExecMainStatus --value {UNIT}").strip()
    assert status == str(BROKEN), status
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert f"the scenario's duration elapsed; testbed removed; measured in {run}" in journal, journal
    assert "6 of 7 asserts held" in journal, journal
    assert 'ending = "elapsed"' in machine.succeed(f"cat {run}/run.toml")
    report = judged(f"{run}/report/asserts.csv")
    verdicts = {key: r["verdict"] for key, r in report.items()}
    assert verdicts == {
        ("probe-delivered", "rate >= 0.9"): "pass",
        ("probe-delay", "med < 0.1"): "pass",
        ("probe-delay", "p(95) < 1"): "pass",
        ("probe-delay", "count >= 2000"): "pass",
        ("cut-heals", "max < 30"): "pass",
        ("cut-heals", "count == 1"): "pass",
        ("download-carries", "count >= 25"): "pass",
        ("download-carries", "med > 0"): "pass",
        ("upload-delivered", "rate >= 0.5"): "pass",
        ("control-airtime", "count >= 100"): "pass",
        ("control-airtime", "max < 50"): "pass",
        ("no-gap", "max < 1"): "fail",
    }, verdicts
    machine.log(f"report: {report}")

with subtest("each value of the report is the one worked out from the flows' files"):
    probe = rows(f"{run}/flows/reroute.csv")
    # delivered from 40 s to 75 s: each datagram sent in the window, received whenever.
    got = {r["seq"] for r in probe if r["event"] == "received"}
    window = [r["seq"] for r in probe if r["event"] == "sent" and PROBE_START <= float(r["t_s"]) < CUT]
    rate = sum(seq in got for seq in window) / len(window)
    # Both divide two whole numbers, rounded once.
    assert float(report[("probe-delivered", "rate >= 0.9")]["value"]) == rate, (report, rate)
    # The delay of every datagram received.
    delays = [float(r["t_s"]) - float(r["sent_s"]) for r in probe if r["event"] == "received"]
    delay = report[("probe-delay", "p(95) < 1")]
    assert close(delay["value"], nearest_rank(delays, 95)), (delay, nearest_rank(delays, 95))
    assert delay["samples"] == str(len(delays)), (delay, len(delays))
    # The median is p(50), a sample: not the mean of the middle two.
    median = report[("probe-delay", "med < 0.1")]
    assert close(median["value"], nearest_rank(delays, 50)), (median, nearest_rank(delays, 50))
    # The reroute: from the last arrival before the cut as played (its time, late by late_ms), the longest silence
    # until the probe's window ends.
    (cut,) = [float(r["t_s"]) + int(r["late_ms"]) / 1000 for r in rows(f"{run}/events.csv") if r["kind"] == "link_cut"]
    arrivals = sorted(times(probe, "received"))
    last = max(t for t in arrivals if t <= cut)
    after = [t for t in arrivals if last <= t <= PROBE_END]
    reroute = max(b - a for a, b in itertools.pairwise(after))
    heals = report[("cut-heals", "max < 30")]
    assert close(heals["value"], reroute), (heals, reroute)
    longest = max(b - a for a, b in itertools.pairwise(arrivals))
    gap = report[("no-gap", "max < 1")]
    assert close(gap["value"], longest) and longest >= RESTORE - CUT, (gap, longest)
    assert gap["reason"] == f"max = {gap['value']}, not < 1", gap
    machine.log(f"delivered {rate}, p(95) delay {nearest_rank(delays, 95)} s, reroute {reroute} s, gap {longest} s")

with subtest("assess judges the run again as it did, and by another scenario's asserts that all hold"):
    status, out = machine.execute(f"skein-sim assess {run} 2>&1")
    assert status == FAILED and "exists and is not empty" in out, (status, out)
    status, out = machine.execute(f"skein-sim assess {run} --out /tmp/again")
    assert status == BROKEN and "6 of 7 asserts held" in out, (status, out)
    machine.succeed(f"cmp {run}/report/asserts.csv /tmp/again/asserts.csv")
    out = machine.succeed(f"skein-sim assess {run} --out /tmp/holding --scenario {params['holding']}")
    assert "6 of 6 asserts held" in out, out
