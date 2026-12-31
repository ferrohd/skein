# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""VM test sim-routes (S2.13c; 08 §2.4, §4, ADR-133): skein-sim judges a run's routing asserts by its nodes' best routes
(metrics/originators.csv) and its events.csv. Nodes 1, 4 and 7 stand in a triangle, 100 m apart, 4–7 the strongest
link:
- every node's table soon holds the two others;
- the cut of link 4–7 at 100 s and again at 200 s makes the routes over it switch through node 1, and its restore at
  160 s brings them back;
- no next hops run in a loop that two snapshots in a row show, sharing at least two nodes (ADR-205); every snapshot in
  a loop, counted or not, is logged before skein-sim's verdict is checked, so a failure shows its seconds and nodes;
- the crash of node 1 at 230 s, while the link is cut, leaves the routes between 4 and 7 nowhere to go: the assert
  built to fail, so skein-sim exits 1.
This script works out each value of the report from the files on its own.

params: scenario (the run, which ends by itself), guest_files (guest_files.py, which reads a file or a long output
whole).
"""

import itertools
import math
import runpy
from collections import defaultdict
from datetime import timedelta

guest_files = runpy.run_path(params["guest_files"])

UNIT = "skein-sim-run"
RUNS = "/var/lib/skein-sim/runs/sim-routes"
NODES = (1, 4, 7)
DURATION = 260.0
# Exit statuses (ADR-127): an assert did not hold.
BROKEN = 1

Dumps = dict[int, dict[float, dict[int, tuple[int, str]]]]
# A second's snapshot: each node's last dump in it, with its time.
Snapshot = dict[int, tuple[float, dict[int, tuple[int, str]]]]
# The nodes a loop shares with one of the second before's, at least, for the two to be one loop that lasted (ADR-205).
LASTING_LOOP_SHARES = 2


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def dumps_of(table: list[dict[str, str]]) -> Dumps:
    """Each node's dumps by the time they answered, within the run: each originator's next hop and band."""
    dumps: Dumps = defaultdict(lambda: defaultdict(dict))
    for r in table:
        if float(r["t_s"]) < DURATION:
            dumps[int(r["node"])][float(r["t_s"])][int(r["originator_node"])] = (int(r["next_hop_node"]), r["band"])
    return dumps


def played(events: list[dict[str, str]], kind: str) -> list[float]:
    """When each event of `kind` started: its time in the scenario, late by its late_ms."""
    return sorted(float(r["t_s"]) + int(r["late_ms"]) / 1000 for r in events if r["kind"] == kind)


def switches(dumps: Dumps, starts: list[float], through) -> list[float]:
    """After each event, each route that `through(node, originator, next_hop)` says went its way at the node's last dump
    before it: the time to the first dump that shows it another way, until the next event; infinite if none does."""
    samples = []
    for at, horizon in zip(starts, [*starts[1:], DURATION]):
        for node in sorted(dumps):
            before = [t for t in dumps[node] if t <= at]
            if not before:
                continue
            for originator, (hop, _) in sorted(dumps[node][max(before)].items()):
                if not through(node, originator, hop):
                    continue
                after = [
                    t
                    for t in sorted(dumps[node])
                    if at < t < horizon
                    and originator in dumps[node][t]
                    and not through(node, originator, dumps[node][t][originator][0])
                ]
                samples.append(after[0] - at if after else math.inf)
    return samples


def snapshots(dumps: Dumps) -> dict[int, Snapshot]:
    """Each second's snapshot, by the second."""
    seconds: dict[int, Snapshot] = defaultdict(dict)
    for node, by_time in dumps.items():
        for t in sorted(by_time):
            seconds[int(t)][node] = (t, by_time[t])
    return dict(sorted(seconds.items()))


def cycles(snapshot: Snapshot, towards: int) -> set[frozenset[int]]:
    """The loops of the snapshot's next hops towards `towards`, each as the nodes it goes round."""
    following = {node: routes[towards][0] for node, (_, routes) in snapshot.items() if towards in routes}
    found = set()
    for start in following:
        path, at = [], start
        while at != towards and at in following and at not in path:
            path.append(at)
            at = following[at]
        if at in path:
            found.add(frozenset(path[path.index(at) :]))
    return found


def looped_snapshots(dumps: Dumps) -> list[str]:
    """Each snapshot towards each node that ran in a loop, counted or not, with its nodes' next hops: the log's lines."""
    lines = []
    for second, snapshot in snapshots(dumps).items():
        for towards in NODES:
            for cycle in sorted(cycles(snapshot, towards), key=sorted):
                dumped = {node: (snapshot[node][0], *snapshot[node][1][towards]) for node in sorted(cycle)}
                lines.append(
                    f"second {second}, towards node {towards}: a loop of nodes {sorted(cycle)}, each node's dump "
                    f"(time, next hop, band): {dumped}"
                )
    return lines


def loops(dumps: Dumps) -> tuple[int, int]:
    """Of each second's snapshot towards each node: how many ran in a loop that shares at least two nodes with one of the
    snapshot of the second before towards the same node (ADR-205), of how many."""
    seconds = snapshots(dumps)
    looped = 0
    for second, snapshot in seconds.items():
        before = seconds.get(second - 1)
        for towards in NODES:
            if before is not None and any(
                len(now & earlier) >= LASTING_LOOP_SHARES
                for now in cycles(snapshot, towards)
                for earlier in cycles(before, towards)
            ):
                looped += 1
    return looped, len(seconds) * len(NODES)


def close(reported: str, worked_out: float) -> bool:
    """Whether a value of the report is the one worked out here."""
    return reported == "inf" if math.isinf(worked_out) else math.isclose(float(reported), worked_out, abs_tol=1e-9)


machine.wait_for_unit("multi-user.target")

with subtest("the run ends by itself, and the assert built to fail makes skein-sim exit 1"):
    machine.succeed(f"systemd-run --unit={UNIT} skein-sim run {params['scenario']}")
    machine.wait_until_succeeds(
        f"systemctl show -p ActiveState --value {UNIT} | grep -qx failed", timeout=timedelta(seconds=600)
    )
    status = machine.succeed(f"systemctl show -p ExecMainStatus --value {UNIT}").strip()
    journal = machine.succeed(f"journalctl -u {UNIT} -o cat")
    assert status == str(BROKEN), (status, journal)
    assert "the scenario's duration elapsed; testbed removed" in journal, journal
    (run,) = machine.succeed(f"ls {RUNS}").split()
    run = f"{RUNS}/{run}"
    dumps = dumps_of(rows(f"{run}/metrics/originators.csv"))
    # Before skein-sim's verdict is checked, so a failure of no-loops shows the snapshots (#812).
    looped_lines = looped_snapshots(dumps)
    machine.log(
        f"{len(looped_lines)} snapshots in a loop, counted or not" + "".join(f"\n  {line}" for line in looped_lines)
    )
    assert "4 of 5 asserts held" in journal, journal
    report = {(r["assert"], r["threshold"]): r for r in rows(f"{run}/report/asserts.csv")}
    machine.log(f"report: {report}")
    verdicts = {key: r["verdict"] for key, r in report.items()}
    assert verdicts == {
        ("formed", "max <= 30"): "pass",
        ("cut-switches", "max < 30"): "pass",
        ("cut-switches", "count >= 4"): "pass",
        ("route-4-to-7", "max > 0"): "pass",
        ("no-loops", "rate == 0"): "pass",
        ("crash-switches", "max < 30"): "fail",
    }, verdicts

with subtest("each value of the report is the one worked out from the routes and the events"):
    events = rows(f"{run}/events.csv")
    formed = [
        min((t for t, routes in dumps[node].items() if set(NODES) - {node} <= routes.keys()), default=math.inf)
        for node in NODES
    ]
    assert close(report[("formed", "max <= 30")]["value"], max(formed)), (report, formed)

    def over_link(node: int, originator: int, hop: int) -> bool:
        return {node, hop} == {4, 7}

    cuts = switches(dumps, played(events, "link_cut"), over_link)
    switched = report[("cut-switches", "max < 30")]
    assert switched["samples"] == str(len(cuts)) and close(switched["value"], max(cuts)), (switched, cuts)

    def through_1(node: int, originator: int, hop: int) -> bool:
        return node != 1 and originator != 1 and hop == 1

    crash = switches(dumps, played(events, "crash"), through_1)
    crashed = report[("crash-switches", "max < 30")]
    assert crash and math.isinf(max(crash)), crash
    assert crashed["value"] == "inf" and crashed["samples"] == str(len(crash)), (crashed, crash)
    # Node 4's route to 7: its changes between dumps in a row that hold it, per minute of the run.
    held = [dumps[4][t][7] for t in sorted(dumps[4]) if 7 in dumps[4][t]]
    changes = sum(1 for a, b in itertools.pairwise(held) if a != b) / (DURATION / 60)
    assert close(report[("route-4-to-7", "max > 0")]["value"], changes), (report, changes)
    looped, of = loops(dumps)
    assert looped == 0 and report[("no-loops", "rate == 0")]["samples"] == str(of), (report, looped, of)
    machine.log(f"formed {formed}, cut switches {cuts}, crash switches {crash}, 4 to 7: {changes:.3f} changes/min")
