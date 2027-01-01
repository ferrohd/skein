# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Experiment medium-backlog (#408, #457): does a dead link back up wmediumd's medium by seconds, and does a lossy one
stall the frames after a lost one?

Each run cuts a link, or degrades it (run d), from 75 s to 85 s under a probe of 50 datagrams a second, and keeps in
$out/medium-backlog/<run>/:
- run/: the run's directory (flows, metrics, airtime, events, report);
- hwsim-before.txt, hwsim-end.txt: `ethtool -S` of each radio at 70 s and at 104 s of the run;
- wmediumd.log, skein-sim.log: their journals, with Unix times;
- summary.txt: what the script works out from those files, also in its log:
  - each probe's datagrams by the second they were sent (sent, received, the longest delay), and those later than
    LATE, with when they were sent and when they arrived;
  - each probe's datagrams sent from 75 s to 85 s: received, the median, 95th percentile and longest delay, and how
    many were later than HELD, as long as the receiver's reorder buffer holds the frames after a lost one;
  - the sender's route to each probe's receiver, each change from 70 s;
  - each sender's frames and tries of each band each second, by when wmediumd put them on the medium (airtime.csv),
    and each band's busy share (channel.csv);
  - each sender's frames of the category `other` each second, BARs among them (#457), with their tries and airtime;
  - the frames each sender gave up to each probe's receiver after all their tries, each second, BARs among them
    (stations.csv's tx_failed);
  - wmediumd's tx status reports that hwsim refused (a frame it no longer holds), each band's count and times;
  - each radio's d_tx_dropped (frames hwsim freed while it waited for their tx status) before the cut and at the end;
  - each radio's airtime AQL holds pending for VO and BE (mac80211's debugfs aql_pending) before the cut and at the
    end: before #457, a management frame's airtime, charged and refunded to different access categories, stayed in
    VO for good.

Nothing is asserted but that each run ends: it is a record (#408), for the fix to be judged by.

params: runs, each a name, its scenario, its nodes, its probes (name, sender, receiver); guest_files (guest_files.py,
which reads a file or a long output whole).
"""

import itertools
import re
import runpy
import shlex
import tempfile
import time
from collections import defaultdict
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])

OUT = "/tmp/medium-backlog"
CUT, RESTORE = 75.0, 85.0
# When hwsim's counters are read, in seconds of the run: before the cut, and after the probes (until 100 s) while the
# testbed is still up (until 110 s).
BEFORE_CUT, AT_END = 70.0, 104.0
# The seconds of the run the summary lists, around the cut.
FROM, UNTIL = 70, 106
# A datagram later than this, in seconds, is listed with its times.
LATE = 1.0
# A datagram later than this, in seconds, waited as long as the receiver's reorder buffer holds the frames after a lost
# one, HT_RX_REORDER_BUF_TIMEOUT (net/mac80211/rx.c): HZ / 10, less the time from its frame to the one lost (#457).
HELD = 0.09
# wmediumd's report of a tx status that hwsim refused: HWSIM_CMD_TX_INFO_FRAME (3) for a frame it no longer holds.
REFUSED = re.compile(r"^(\d+\.\d+) .*nl: cmd 3, seq -?\d+: Invalid argument$")


def wall_clock() -> float:
    return float(machine.succeed("date +%s.%N"))


def sleep_until(start: float, at: float) -> None:
    """Sleeps until `at` seconds of the run that started at `start` (the VM's Unix time)."""
    wait = start + at - wall_clock()
    if wait > 0:
        time.sleep(wait)


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def radios(node: int) -> list[str]:
    return machine.succeed(
        f"ip netns exec skein-{node} sh -c 'for d in /sys/class/net/*/phy80211; do basename ${{d%/phy80211}}; done'"
    ).split()


def counters(nodes: list[int]) -> str:
    """`ethtool -S` of each radio of `nodes`, each under a line `node N radio R`."""
    text = []
    for node in nodes:
        for radio in radios(node):
            text.append(f"node {node} radio {radio}")
            text.append(machine.succeed(f"ip netns exec skein-{node} ethtool -S {radio}"))
    return "\n".join(text)


def dropped(text: str) -> dict[str, int]:
    """Each radio's d_tx_dropped in counters' text."""
    found = {}
    radio = ""
    for line in text.splitlines():
        if line.startswith("node "):
            radio = line
        elif match := re.match(r"^\s*d_tx_dropped: (\d+)$", line):
            found[radio] = int(match.group(1))
    return found


def aql_pending(nodes: list[int]) -> dict[str, str]:
    """Each radio's airtime pending in AQL for VO and BE (mac80211's debugfs aql_pending), by node and radio."""
    found = {}
    for node in nodes:
        for radio in radios(node):
            phy = machine.succeed(f"ip netns exec skein-{node} cat /sys/class/net/{radio}/phy80211/name").strip()
            status, text = machine.execute(f"cat /sys/kernel/debug/ieee80211/{phy}/aql_pending")
            pending = dict(re.findall(r"^(VO|BE)\s+(\d+) us$", text, re.MULTILINE)) if status == 0 else {}
            found[f"node {node} radio {radio}"] = (
                f"VO {pending['VO']} us, BE {pending['BE']} us" if len(pending) == 2 else "unreadable"
            )
    return found


def save(text: str, path: str) -> None:
    with tempfile.NamedTemporaryFile("w", suffix=".txt") as file:
        file.write(text)
        file.flush()
        machine.copy_from_host(file.name, path)


def probe_summary(name: str, table: list[dict[str, str]]) -> list[str]:
    sent: dict[int, int] = defaultdict(int)
    received: dict[int, int] = defaultdict(int)
    longest: dict[int, float] = defaultdict(float)
    late = []
    for row in table:
        if row["event"] == "sent":
            sent[int(float(row["t_s"]))] += 1
        elif row["event"] == "received":
            at, then = float(row["t_s"]), float(row["sent_s"])
            second = int(then)
            received[second] += 1
            longest[second] = max(longest[second], at - then)
            if at - then > LATE:
                late.append((then, at))
    lines = [f"probe {name}: by second sent: sent, received, longest delay (s)"]
    for second in range(FROM, 100):
        lines.append(f"  {second:3d}: {sent[second]:3d} {received[second]:3d} {longest[second]:7.3f}")
    if late:
        first_sent, last_sent = min(t for t, _ in late), max(t for t, _ in late)
        first_at, last_at = min(a for _, a in late), max(a for _, a in late)
        lines.append(
            f"  {len(late)} later than {LATE} s: sent {first_sent:.3f}–{last_sent:.3f} s, "
            f"arrived {first_at:.3f}–{last_at:.3f} s"
        )
    else:
        lines.append(f"  none later than {LATE} s")
    return lines


def window_summary(name: str, table: list[dict[str, str]]) -> list[str]:
    """The probe's datagrams sent from CUT to RESTORE: how many were received, their delays, and those later than
    HELD."""
    sent = [r for r in table if r["event"] == "sent" and CUT <= float(r["t_s"]) < RESTORE]
    delays = sorted(
        float(r["t_s"]) - float(r["sent_s"])
        for r in table
        if r["event"] == "received" and CUT <= float(r["sent_s"]) < RESTORE
    )
    if not delays:
        return [f"probe {name}, sent {CUT:.0f}–{RESTORE:.0f} s: {len(sent)} sent, none received"]
    p95 = delays[max(0, -(-len(delays) * 95 // 100) - 1)]
    held = sum(1 for d in delays if d > HELD)
    line = (
        f"probe {name}, sent {CUT:.0f}–{RESTORE:.0f} s: {len(sent)} sent, {len(delays)} received; delay median "
        f"{delays[len(delays) // 2]:.3f} s, p(95) {p95:.3f} s, longest {delays[-1]:.3f} s; {held} later than {HELD} s"
    )
    return [line]


def route_summary(table: list[dict[str, str]], node: int, towards: int) -> list[str]:
    lines = [f"node {node}'s route to node {towards}: each change from {FROM} s (t, next hop, band, Mb/s)"]
    last = None
    for row in sorted(table, key=lambda r: float(r["t_s"])):
        if row["node"] != str(node) or row["originator_node"] != str(towards) or float(row["t_s"]) < FROM:
            continue
        route = (row["next_hop_node"], row["band"])
        if route != last:
            lines.append(f"  {float(row['t_s']):8.3f}: via {route[0]} on {route[1]}, {row['throughput_mbps']}")
            last = route
    return lines


def airtime_summary(airtime: list[dict[str, str]], channel: list[dict[str, str]], node: int) -> list[str]:
    frames: dict[tuple[str, int], int] = defaultdict(int)
    tries: dict[tuple[str, int], int] = defaultdict(int)
    for row in airtime:
        if row["node"] == str(node):
            key = (row["band"], int(float(row["t_s"])))
            frames[key] += int(row["frames"])
            tries[key] += int(row["tries"])
    busy = {(row["band"], int(float(row["t_s"]))): row["busy_pct"] for row in channel}
    bands = sorted({band for band, _ in frames} | {band for band, _ in busy})
    lines = [f"node {node}'s frames and tries each second on the medium, and the band's busy %: {', '.join(bands)}"]
    for second in range(FROM, UNTIL):
        cells = [
            f"{frames[(band, second)]:4d} {tries[(band, second)]:5d} {busy.get((band, second), '-'):>7}"
            for band in bands
        ]
        lines.append(f"  {second:3d}: " + " | ".join(cells))
    return lines


def other_summary(airtime: list[dict[str, str]], node: int) -> list[str]:
    """The node's frames of the category `other` (control frames, BARs among them) each second they were on the medium,
    with their tries and airtime, from FROM to UNTIL; the seconds with none are left out."""
    seen: dict[tuple[int, str], list[int]] = defaultdict(lambda: [0, 0, 0])
    for row in airtime:
        second = int(float(row["t_s"]))
        if row["node"] == str(node) and row["category"] == "other" and FROM <= second < UNTIL:
            cell = seen[(second, row["band"])]
            cell[0] += int(row["frames"])
            cell[1] += int(row["tries"])
            cell[2] += int(row["airtime_us"])
    if not seen:
        return [f"node {node}'s frames of the category other: none from {FROM} s to {UNTIL} s"]
    lines = [f"node {node}'s frames of the category other each second (band: frames, tries, airtime in us)"]
    for (second, band), (frames, tries, us) in sorted(seen.items()):
        lines.append(f"  {second:3d}: {band}: {frames} {tries} {us}")
    return lines


def failed_summary(stations: list[dict[str, str]], node: int, towards: int) -> list[str]:
    """The frames the node gave up to `towards` after all their tries, BARs among them, each second (the increase of
    the station's tx_failed), from FROM to UNTIL, each band apart; the seconds with none are left out."""
    lines = [f"node {node}'s frames to node {towards} given up each second (band: frames)"]
    for band in sorted({r["band"] for r in stations}):
        samples = sorted(
            (float(r["t_s"]), int(r["tx_failed"]))
            for r in stations
            if r["node"] == str(node) and r["station_node"] == str(towards) and r["band"] == band
        )
        for (_, before), (t, after) in itertools.pairwise(samples):
            if FROM <= t < UNTIL and after > before:
                lines.append(f"  {int(t) - 1:3d}: {band}: {after - before}")
    if len(lines) == 1:
        lines.append(f"  none from {FROM} s to {UNTIL} s")
    return lines


def refused_summary(journal: str, start: float) -> list[str]:
    times = [float(m.group(1)) - start for line in journal.splitlines() if (m := REFUSED.match(line))]
    if not times:
        return ["wmediumd: no tx status refused"]
    return [
        f"wmediumd: {len(times)} tx status reports refused, from {min(times):.3f} s to {max(times):.3f} s of the run"
    ]


machine.wait_for_unit("multi-user.target")

for run in params["runs"]:
    name, nodes, probes = run["name"], run["nodes"], run["probes"]
    out = f"{OUT}/{name}"
    unit = f"medium-backlog-{name}"
    with subtest(
        f"run {name}: the link cut or degraded from {CUT:.0f} s to {RESTORE:.0f} s under the probes "
        f"{[p['name'] for p in probes]}"
    ):
        machine.succeed(f"mkdir -p {out}")
        machine.succeed(f"systemd-run --unit={unit} skein-sim run {run['scenario']} --out {out}/run")
        machine.wait_until_succeeds(f"grep -q '^start = ' {out}/run/run.toml", timeout=timedelta(seconds=240))
        (line,) = [line for line in machine.succeed(f"cat {out}/run/run.toml").splitlines() if line.startswith("start")]
        start_utc = line.split('"')[1]
        start = float(machine.succeed(f"date -d {shlex.quote(start_utc)} +%s.%N"))
        sleep_until(start, BEFORE_CUT)
        before = counters(nodes)
        aql_before = aql_pending(nodes)
        sleep_until(start, AT_END)
        end = counters(nodes)
        aql_end = aql_pending(nodes)
        machine.wait_until_succeeds(
            f"journalctl -u {unit} -o cat | grep -q 'testbed removed'", timeout=timedelta(seconds=120)
        )
        save(before, f"{out}/hwsim-before.txt")
        save(end, f"{out}/hwsim-end.txt")
        # From t = 0: the run before's lines are not this run's. Read whole (guest_files.py): a piece the console
        # dropped would silently shorten the refused count and wmediumd.log.
        wmediumd = guest_files["output"](
            machine, f"journalctl -u wmediumd -o short-unix --no-pager --since=@{int(start)}"
        ).decode()
        save(wmediumd, f"{out}/wmediumd.log")
        machine.succeed(f"journalctl -u {unit} -o short-unix --no-pager > {out}/skein-sim.log")

        summary = [f"run {name} (t = 0 at {start_utc})"]
        for probe in probes:
            table = rows(f"{out}/run/flows/{probe['name']}.csv")
            summary += probe_summary(probe["name"], table)
            summary += window_summary(probe["name"], table)
        originators = rows(f"{out}/run/metrics/originators.csv")
        for probe in probes:
            summary += route_summary(originators, probe["from"], probe["to"])
        airtime, channel = rows(f"{out}/run/metrics/airtime.csv"), rows(f"{out}/run/metrics/channel.csv")
        for sender in sorted({probe["from"] for probe in probes}):
            summary += airtime_summary(airtime, channel, sender)
            summary += other_summary(airtime, sender)
        stations = rows(f"{out}/run/metrics/stations.csv")
        for probe in probes:
            summary += failed_summary(stations, probe["from"], probe["to"])
        summary += refused_summary(wmediumd, start)
        summary.append(f"d_tx_dropped before the cut: {dropped(before)}")
        summary.append(f"d_tx_dropped at the end: {dropped(end)}")
        summary.append(f"AQL pending before the cut: {aql_before}")
        summary.append(f"AQL pending at the end: {aql_end}")
        text = "\n".join(summary)
        machine.log(text)
        save(text + "\n", f"{out}/summary.txt")

with subtest("the record"):
    # copy_from_machine copies through the driver's shared directory (/tmp/shared in the VM), which outlives a run of
    # the driver: a copy left there by an earlier run would take this one inside it.
    machine.succeed(f"rm -rf /tmp/shared/{OUT.rsplit('/', 1)[1]}")
    machine.copy_from_machine(OUT, "")
