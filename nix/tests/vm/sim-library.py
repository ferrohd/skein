# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Experiment sim-library (S2.14a; 08 §2.5, ADR-187): every scenario of the library runs, at `size` nodes if it scales,
at its own size if not, one after the other.

Kept in $out/sim-library/:
- runs/<scenario>/: each run's directory (flows, metrics, events, report);
- runs/<scenario>.log: its skein-sim journal;
- summary.md: each run's verdicts, and what each scenario measures without judging it (ADR-187): when `mesh5` joined
  (cold-start), node 1's route to node 5 and the probe's longest silences (the diamonds), every node's `mesh5` channel
  around the radar (dfs-radar), the CoT each EUD got (grid-walk), each node's next hop to the chain's last at the
  flow's middle (the chains, ADR-195), what the gray link did to node 1's route, the probe and batman-adv's estimate
  (the gray zones, ADR-213), each restart's reroute and what became of each restarted node's broadcasts
  (node-churn, ADR-201), the CoT delivered (dense, T7), and the split and the merge in RFC 6412's terms
  (partition-merge, ADR-203).

Each run must end; the experiment fails if any assert did not hold, after the record is kept.

params: size, scenarios (the library's directory), guest_files (guest_files.py, which reads a file or a long output
whole).
"""

import itertools
import runpy
import tomllib
from collections import Counter, defaultdict
from datetime import timedelta
from pathlib import Path

guest_files = runpy.run_path(params["guest_files"])

OUT = "/tmp/sim-library"
SCENARIOS = Path(params["scenarios"])
SIZE: int = params["size"]
# skein-sim's exit statuses (ADR-127): every assert held, one did not; anything else is the run's own failure.
HELD, BROKEN = 0, 1
# The diamonds: node 1's route to node 5 is what they move.
DIAMONDS = ("degraded-not-dead", "degraded-not-dead-mesh24", "marginal-link", "gray-zone", "gray-zone-mesh24")
# The gray zones (ADR-213): the diamond's 1–2 gray; batman-adv's estimate of a link settles in about 8.5 s (ADR-203),
# so its floor is read from this long after the link turned gray.
GRAY_ZONES = ("gray-zone", "gray-zone-mesh24")
GRAY_SETTLED_S = 10.0
# The chains (ADR-195): their bulk flow runs from 90 s to 150 s, the chain's last its receiver.
CHAINS = ("chain-k", "chain-k-mesh24")
CHAIN_MIDDLE_S = 120.0
# node-churn (ADR-201): the events that take a node out, and its flows; the quiet node is drawn 1, the busy one drawn 2.
FAILURES = ("crash", "node_down", "reboot")
CHURN_BROADCASTS = ("every-eud", "busy")
CHURN_PROBES = ("to-quiet", "to-busy")
# A receiver counts for a restarted node's broadcasts only once it is on again and past its own hold: bridge loop
# avoidance's 31 s from its new `bat0`, 2.4 s after a reboot starts (#420, PR #543).
HOLD_S = 33.4
# partition-merge (ADR-203): its probes across the bar, and how long full convergence must hold: RFC 6412 §3.7.5's
# Sustained Convergence Validation Time, "a minimum of 5 seconds".
MERGE_PROBES = ("west-to-east", "east-to-west")
VALIDATION_S = 5.0
# A probe's interval (`PROBE_INTERVAL`, skein-sim-model's traffic): its offered load is 50 datagrams a second.
PROBE_INTERVAL_S = 0.02
# A datagram sent within this of the flow's last may still be on its way: RFC 6412 §3.7.6's Forwarding Delay Threshold,
# RFC 2544 §23's 2 s.
FORWARDING_DELAY_S = 2.0


def rows(path: str) -> list[dict[str, str]]:
    """guest_files.py's: the CSV file's rows, read whole."""
    return guest_files["rows"](machine, path)


def segments(samples: list[tuple[float, str]]) -> list[str]:
    """Consecutive samples with one value, as `value from–to s`."""
    found: list[list] = []
    for t, value in samples:
        if found and found[-1][0] == value:
            found[-1][2] = t
        else:
            found.append([value, t, t])
    return [f"{value} {start:.0f}–{end:.0f} s" for value, start, end in found]


def silences(table: list[dict[str, str]], count: int) -> list[str]:
    """A datagram flow's longest silences at its receiver: the gaps between arrivals in a row."""
    arrivals = sorted(float(row["t_s"]) for row in table if row["event"] == "received")
    gaps = sorted(((b - a, a) for a, b in itertools.pairwise(arrivals)), reverse=True)[:count]
    return [f"{gap:.2f} s from {start:.1f} s" for gap, start in gaps]


def median(values: list[float]) -> float:
    ordered = sorted(values)
    return ordered[len(ordered) // 2] if ordered else float("nan")


def tables(run: str) -> dict[str, list[tuple[float, dict[str, str]]]]:
    """Each node's route table, dump by dump: {originator: next hop}."""
    dumps: dict[str, list[tuple[float, dict[str, str]]]] = defaultdict(list)
    for (t, node), group in itertools.groupby(
        rows(f"{run}/metrics/originators.csv"), key=lambda r: (float(r["t_s"]), r["node"])
    ):
        dumps[node].append((t, {r["originator_node"]: r["next_hop_node"] for r in group}))
    return dumps


def churn(run: str) -> list[str]:
    """node-churn's restarts (ADR-201): for each, the probes' outages, the switch of the routes through its node, and
    after each reboot, what became of the node's broadcasts at each other EUD."""
    events = rows(f"{run}/events.csv")
    start = {id(e): float(e["t_s"]) + float(e["late_ms"]) / 1000 for e in events}
    # Each node's time out: from its off to its on again, and on to the end of its hold for its broadcasts.
    out: dict[str, list[tuple[float, float]]] = defaultdict(list)
    off_at: dict[str, float] = {}
    for e in sorted(events, key=lambda e: start[id(e)]):
        if e["off_s"]:
            off_at[e["node"]] = float(e["off_s"])
        if e["on_s"]:
            out[e["node"]].append((off_at.pop(e["node"]), float(e["on_s"]) + HOLD_S))
    failures = sorted((e for e in events if e["kind"] in FAILURES), key=lambda e: start[id(e)])
    dumps = tables(run)
    arrivals = {
        flow: sorted(float(r["t_s"]) for r in rows(f"{run}/flows/{flow}.csv") if r["event"] == "received")
        for flow in CHURN_PROBES
    }
    lines = [f"- every looped snapshot, counted or not (ADR-205): {loops(dumps)}"]
    for i, event in enumerate(failures):
        at, node = start[id(event)], event["node"]
        horizon = start[id(failures[i + 1])] if i + 1 < len(failures) else float("inf")
        # Each probe's longest silence from the gap that spans the failure until the next (`reroute_s`, ADR-127).
        outages = []
        for flow, times in arrivals.items():
            gaps = [(b - a, a) for a, b in itertools.pairwise(times) if b > at and a < horizon]
            gap, since = max(gaps, default=(float("nan"), at))
            outages.append(f"{flow} {gap:.2f} s from {since:.1f} s")
        switched, stuck = [], 0
        for other, table in dumps.items():
            before = [routes for t, routes in table if t < at]
            if other == node or not before:
                continue
            for originator, hop in before[-1].items():
                if originator == node or hop != node:
                    continue
                after = (t for t, routes in table if at <= t < horizon and routes.get(originator, node) != node)
                when = next(after, None)
                if when is None:
                    stuck += 1
                else:
                    switched.append(when - at)
        routes = (
            f"{len(switched)} switched, median {median(switched):.1f} s, max {max(switched):.1f} s"
            if switched
            else "none switched"
        ) + (f", {stuck} not before the next failure" if stuck else "")
        lines.append(
            f"- {event['kind']} of node {node} at {at:.1f} s: probes {', '.join(outages)}; routes through it: {routes}"
        )
        if event["kind"] == "reboot":
            lines += broadcasts(run, event, out, horizon)
    return lines


def loops(dumps: dict[str, list[tuple[float, dict[str, str]]]]) -> str:
    """Each second and originator whose next hops, from some node, come back to a node before reaching it."""
    last: dict[int, dict[str, dict[str, str]]] = defaultdict(dict)
    for node, table in dumps.items():
        for t, routes in table:
            last[int(t)][node] = routes
    found = []
    for second in sorted(last):
        tables = last[second]
        for originator in sorted({o for routes in tables.values() for o in routes}, key=int):
            for start in sorted(tables, key=int):
                path, at = [start], start
                while (hop := tables.get(at, {}).get(originator)) not in (None, originator):
                    path.append(hop)
                    if hop in path[:-1]:
                        found.append(f"{second} s towards {originator}: {'→'.join(path)}")
                        break
                    at = hop
                else:
                    continue
                break
    return "; ".join(found) or "none"


def broadcasts(run: str, event: dict[str, str], out: dict[str, list[tuple[float, float]]], until: float) -> list[str]:
    """The restarted node's broadcasts from its new instance until the next failure: at each other EUD that was in,
    how many it lost before the first that got through, and when that came, after the node was on (#420)."""
    node, on = event["node"], float(event["on_s"])
    sent: list[tuple[float, str, str]] = []
    got: dict[str, dict[tuple[str, str], float]] = defaultdict(dict)
    # Every EUD sends in `every-eud`: its senders are the EUDs.
    euds: set[str] = set()
    for flow in CHURN_BROADCASTS:
        for r in rows(f"{run}/flows/{flow}.csv"):
            if r["event"] == "sent":
                euds.add(r["sender"])
            if r["sender"] != node or float(r["t_s"] if r["event"] == "sent" else r["sent_s"]) < on:
                continue
            if r["event"] == "sent" and float(r["t_s"]) < until:
                sent.append((float(r["t_s"]), flow, r["seq"]))
            elif r["event"] == "received":
                got[r["receiver"]][(flow, r["seq"])] = float(r["t_s"])
    sent.sort()
    lost, first, shares = [], [], []
    for receiver in sorted(euds - {node}, key=int):
        counted = [s for s in sent if not any(a <= s[0] < b for a, b in out.get(receiver, []))]
        heard = [s for s in counted if (s[1], s[2]) in got[receiver]]
        if counted:
            shares.append(len(heard) / len(counted))
        if heard:
            lost.append(counted.index(heard[0]))
            first.append(heard[0][0] - on)
    share = f"{min(shares, default=float('nan')):.2f}–{max(shares, default=float('nan')):.2f}"
    through = (
        f"median {median(lost):.0f} lost before the first through, which was sent {median(first):.1f} s after on, "
        f"at {len(first)} of {len(shares)}"
        if first
        else f"none through at any of {len(shares)}"
    )
    return [f"  - its broadcasts from on ({on:.1f} s): {len(sent)} sent; at the other EUDs, {through}; share {share}"]


def spread(values: list[float]) -> str:
    """Values as their median and range, in seconds."""
    if not values:
        return "none"
    return f"median {median(values):.1f} s, {min(values):.1f}–{max(values):.1f} s"


def merge(run: str) -> list[str]:
    """partition-merge's split and merge (ADR-203), in RFC 6412's terms, from the instants of the bar's link_cut and
    link_restore: when each node's routes to the far side left; the merge's restoration (RFC 6414 §3.3.5: the bar
    peered, and batman-adv's neighbour again); each probe's first datagram after it (First Route Convergence, §3.6.2);
    full convergence, every node's table holding every other node for VALIDATION_S (§3.6.1, by the route dumps as RFC
    6413 §5.9 allows, so within their 1-s period); and each probe's loss of connectivity (§3.6.5: the datagrams it
    lost from the merge on, over its offered load), its duplicates and its reordering (impaired packets, §3.8.1)."""
    events = {e["kind"]: e for e in rows(f"{run}/events.csv") if e["kind"] in ("link_cut", "link_restore")}
    cut, restore = (float(events[k]["t_s"]) + float(events[k]["late_ms"]) / 1000 for k in ("link_cut", "link_restore"))
    bar = {events["link_cut"]["node"], events["link_cut"]["peer"]}
    dumped = {table: rows(f"{run}/metrics/{table}") for table in ("stations.csv", "neighbours.csv")}
    # The sides: batman-adv's neighbours in the half minute before the split, the bar's link left out.
    links = {
        frozenset((r["node"], r["neighbour_node"]))
        for r in dumped["neighbours.csv"]
        if cut - 30 <= float(r["t_s"]) < cut
    } - {frozenset(bar)}
    side: dict[str, int] = {}
    for i, relay in enumerate(sorted(bar, key=int)):
        frontier = [relay]
        while frontier:
            node = frontier.pop()
            if side.setdefault(node, i) != i:
                raise AssertionError(f"partition-merge: {node} on both sides of the bar")
            frontier += [other for pair in links if node in pair for other in pair if other not in side]
    nodes = set(side)
    dumps = tables(run)
    lines = [
        f"- sides: {' | '.join(', '.join(sorted((n for n in nodes if side[n] == i), key=int)) for i in (0, 1))}",
        f"- every looped snapshot, counted or not (ADR-205): {loops(dumps)}",
    ]

    left, stayed = [], 0
    for node, table in dumps.items():
        before = [routes for t, routes in table if t < cut]
        far = {o for o in (before[-1] if before else {}) if side.get(o) != side[node]}
        for originator in far:
            gone = next((t for t, routes in table if cut <= t < restore and originator not in routes), None)
            if gone is None:
                stayed += 1
            else:
                left.append(gone - cut)
    lines.append(
        f"- the split at {cut:.1f} s: routes to the far side left after {spread(left)}"
        + (f"; {stayed} still there at the merge" if stayed else "")
    )

    def back(table: str, column: str, x: str, y: str, band: str) -> str:
        """When x's dumps hold y again after the merge (as an established station in stations.csv), if they lost it
        in the split."""
        # Each of x's dumps, on either band: a relay always has its bell on `mesh24`, so a dump without y is one.
        held: dict[float, bool] = {}
        for r in dumped[table]:
            if r["node"] == x:
                t = float(r["t_s"])
                here = r["band"] == band and r[column] == y and r.get("plink", "ESTAB") == "ESTAB"
                held[t] = held.get(t, False) or here
        if all(present for t, present in held.items() if cut <= t < restore):
            return "kept through the split"
        again = min((t for t, present in held.items() if t >= restore and present), default=None)
        return f"+{again - restore:.1f} s" if again is not None else "not again"

    a, b = sorted(bar, key=int)
    restored = []
    for band in ("mesh24", "mesh5"):
        peered = [back("stations.csv", "station_node", x, y, band) for x, y in ((a, b), (b, a))]
        heard = [back("neighbours.csv", "neighbour_node", x, y, band) for x, y in ((a, b), (b, a))]
        restored.append(f"{band} peered {' / '.join(peered)}, neighbours {' / '.join(heard)}")
    lines.append(f"- the merge at {restore:.1f} s, restoration of {a}–{b} (at {a} / at {b}): {'; '.join(restored)}")

    complete: dict[str, float | None] = {}
    firsts: list[float] = []
    for node in sorted(nodes, key=int):
        after = [(t, set(routes) >= nodes - {node}) for t, routes in dumps[node] if t >= restore]
        if any(whole for _, whole in after):
            firsts.append(next(t for t, whole in after if whole) - restore)
        complete[node] = next(
            (
                t
                for i, (t, whole) in enumerate(after)
                if whole and after[-1][0] - t >= VALIDATION_S and all(w for u, w in after[i:] if u - t <= VALIDATION_S)
            ),
            None,
        )
    settled = [t for t in complete.values() if t is not None]
    full = max(settled) if len(settled) == len(complete) else None
    lines.append(
        f"- each node's first full table after {spread(firsts)}; full convergence (every table full for "
        f"{VALIDATION_S:.0f} s): "
        + (f"+{full - restore:.1f} s" if full is not None else f"not reached at {len(complete) - len(settled)} nodes")
    )

    for flow in MERGE_PROBES:
        table = rows(f"{run}/flows/{flow}.csv")
        sender = next(r["sender"] for r in table)
        receiver = next(r["receiver"] for r in table)
        got = [r for r in table if r["event"] == "received"]
        before = max((float(r["t_s"]) for r in got if float(r["t_s"]) < cut), default=float("nan"))
        after = min((float(r["t_s"]) for r in got if float(r["t_s"]) >= restore), default=float("nan"))
        route = next((t - restore for t, routes in dumps[sender] if t >= restore and receiver in routes), float("nan"))
        received = {r["seq"] for r in got}
        end = max(float(r["t_s"]) for r in table if r["event"] == "sent")
        lost = sum(
            r["event"] == "sent" and restore <= float(r["t_s"]) < end - FORWARDING_DELAY_S and r["seq"] not in received
            for r in table
        )
        later = [r for r in got if float(r["t_s"]) >= restore]
        seqs = [int(r["seq"]) for r in sorted(later, key=lambda r: float(r["t_s"]))]
        duplicates = len(seqs) - len(set(seqs))
        reordered = sum(y < x for x, y in itertools.pairwise(seqs))
        lines.append(
            f"- {flow} ({sender} → {receiver}): last datagram {cut - before:.2f} s before the split; after the merge "
            f"the sender's route at +{route:.1f} s, the first datagram at +{after - restore:.2f} s; loss of "
            f"connectivity {lost * PROBE_INTERVAL_S:.2f} s; duplicates {duplicates}, reordered {reordered}"
        )
    return lines


def gray(run: str) -> list[str]:
    """A gray zone's gray link (ADR-213), from the instants of its link_gray and link_restore: when node 1's route to 5
    left relay 2 (`route_switch_s`) and came back, its changes per minute through the gray link (T15), the probe's
    delivered share and longest silence then, node 1's failed frames to 2, and batman-adv's estimate of neighbour 2 at
    node 1 before and once settled."""
    instants = {
        e["kind"]: float(e["t_s"]) + float(e["late_ms"]) / 1000
        for e in rows(f"{run}/events.csv")
        if e["kind"] in ("link_gray", "link_restore") and {e["node"], e["peer"]} == {"1", "2"}
    }
    start, end = instants["link_gray"], instants["link_restore"]
    route = [
        (float(r["t_s"]), r["next_hop_node"], r["band"])
        for r in rows(f"{run}/metrics/originators.csv")
        if r["node"] == "1" and r["originator_node"] == "5"
    ]
    left = next((t - start for t, hop, _ in route if start < t < end and hop != "2"), None)
    back = next((t - end for t, hop, _ in route if t >= end and hop == "2"), None)
    inside = [(hop, band) for t, hop, band in route if start <= t < end]
    changes = sum(a != b for a, b in itertools.pairwise(inside))
    minutes = (end - start) / 60
    probe = rows(f"{run}/flows/{next(Path(path).name for path in machine.succeed(f'ls {run}/flows').split())}")
    sent = {r["seq"] for r in probe if r["event"] == "sent" and start <= float(r["t_s"]) < end}
    got = {r["seq"] for r in probe if r["event"] == "received"}
    # The silences that overlap the gray link: the one its start opened included.
    arrivals = sorted(float(r["t_s"]) for r in probe if r["event"] == "received")
    gaps = sorted(((b - a, a) for a, b in itertools.pairwise(arrivals) if b > start and a < end), reverse=True)
    quiet = "; ".join(f"{gap:.2f} s from {since:.1f} s" for gap, since in gaps[:3])
    failed: dict[str, list[int]] = defaultdict(list)
    for r in rows(f"{run}/metrics/stations.csv"):
        if r["node"] == "1" and r["station_node"] == "2" and start <= float(r["t_s"]) < end:
            failed[r["band"]].append(int(r["tx_failed"]))
    estimate: dict[tuple[str, bool], list[float]] = defaultdict(list)
    for r in rows(f"{run}/metrics/neighbours.csv"):
        t = float(r["t_s"])
        if r["node"] == "1" and r["neighbour_node"] == "2" and (t < start or start + GRAY_SETTLED_S <= t < end):
            estimate[(r["band"], t >= start)].append(float(r["throughput_mbps"]))
    estimates = []
    for band in sorted({band for band, _ in estimate}):
        before, then = estimate[(band, False)], estimate[(band, True)] or [float("nan")]
        estimates.append(
            f"{band} {median(before):.1f} Mb/s before, then median {median(then):.1f}, {min(then):.1f}–{max(then):.1f}"
        )
    switch = f"after {left:.1f} s" if left is not None else "never"
    again = f"{back:.1f} s after the restore" if back is not None else "never"
    delivered = len(sent & got)
    frames = ", ".join(f"{band} {max(v) - min(v)}" for band, v in sorted(failed.items()))
    return [
        (
            f"- the gray link {start:.1f}–{end:.1f} s: node 1's route to 5 left relay 2 {switch}; {changes} changes "
            f"through it ({changes / minutes:.2f} a minute, T15); back on relay 2 {again}"
        ),
        (
            f"- the probe through it: {delivered} of {len(sent)} delivered ({delivered / len(sent):.3f}); its longest "
            f"silences: {quiet}"
        ),
        f"- node 1's failed frames to 2 through it: {frames}",
        (
            f"- batman-adv's estimate of neighbour 2 at node 1 (from {GRAY_SETTLED_S:.0f} s into the gray link): "
            f"{'; '.join(estimates)}"
        ),
    ]


def measured(name: str, run: str) -> list[str]:
    """What the scenario measures without judging it (ADR-187)."""
    lines = []
    if name == "cold-start":
        joined: dict[str, float] = {}
        for row in rows(f"{run}/metrics/neighbours.csv"):
            if row["band"] == "mesh5":
                joined.setdefault(row["node"], float(row["t_s"]))
        lines.append(f"- first `mesh5` neighbour, by node: {dict(sorted(joined.items(), key=lambda kv: int(kv[0])))}")
    if name in DIAMONDS:
        route = [
            (float(row["t_s"]), f"{row['next_hop_node']}/{row['band']}")
            for row in rows(f"{run}/metrics/originators.csv")
            if row["node"] == "1" and row["originator_node"] == "5"
        ]
        lines.append(f"- node 1's next hop to 5 (node/band): {', '.join(segments(route))}")
        changes = sum(a[1] != b[1] for a, b in itertools.pairwise(route))
        lines.append(f"- its changes: {changes}")
        flow = next(Path(path).name for path in machine.succeed(f"ls {run}/flows").split())
        lines.append(f"- the probe's longest silences: {'; '.join(silences(rows(f'{run}/flows/{flow}'), 5))}")
    if name in GRAY_ZONES:
        lines += gray(run)
    if name == "dfs-radar":
        channels: dict[str, list[tuple[float, str]]] = defaultdict(list)
        for row in rows(f"{run}/metrics/interfaces.csv"):
            if row["band"] == "mesh5":
                channels[row["node"]].append((float(row["t_s"]), row["frequency_mhz"] or "none"))
        for node in sorted(channels, key=int):
            lines.append(f"- node {node}'s `mesh5` (MHz): {', '.join(segments(channels[node]))}")
        flow = next(Path(path).name for path in machine.succeed(f"ls {run}/flows").split())
        lines.append(f"- the probe's longest silences: {'; '.join(silences(rows(f'{run}/flows/{flow}'), 5))}")
    if name in CHAINS:
        last = str(SIZE)
        hops: dict[int, str] = {}
        for row in rows(f"{run}/metrics/originators.csv"):
            if row["originator_node"] == last and float(row["t_s"]) >= CHAIN_MIDDLE_S:
                hops.setdefault(int(row["node"]), f"{row['node']}->{row['next_hop_node']}/{row['band']}")
        lines.append(
            f"- next hops to node {last} at {CHAIN_MIDDLE_S:.0f} s: {', '.join(hops[node] for node in sorted(hops))}"
        )
    if name == "node-churn":
        lines += churn(run)
    if name == "partition-merge":
        lines += merge(run)
    if name == "dense":
        table = rows(f"{run}/flows/sa.csv")
        sent = sum(row["event"] == "sent" for row in table)
        got = sum(row["event"] == "received" for row in table)
        expected = sent * (SIZE - 1)
        lines.append(
            f"- CoT from every EUD: {sent} sent, {got} of {expected} deliveries ({got / expected:.4f}; T7: 0.99)"
        )
    if name == "grid-walk":
        table = rows(f"{run}/flows/sa.csv")
        sent = sum(row["event"] == "sent" for row in table)
        got = Counter(row["receiver"] for row in table if row["event"] == "received")
        shares = {receiver: f"{count / sent:.3f}" for receiver, count in sorted(got.items(), key=lambda kv: int(kv[0]))}
        lines.append(f"- CoT from node 1: {sent} sent; the share each EUD got: {shares}")
    return lines


machine.wait_for_unit("multi-user.target")
machine.succeed(f"mkdir -p {OUT}/runs")

summary = [f"# sim-library at {SIZE} nodes\n"]
verdicts: dict[str, int] = {}
for path in sorted(SCENARIOS.glob("*.toml")):
    scenario = tomllib.loads(path.read_text())
    name = scenario["name"]
    nodes = f"--nodes {SIZE}" if "node_count" in scenario else ""
    out = f"{OUT}/runs/{name}"
    with subtest(f"{name}: the run ends ({scenario['duration_s']} s)"):
        # A unit of its own, waited for: its status is skein-sim's.
        status, _ = machine.execute(
            f"systemd-run --wait --collect --unit=library-{name} skein-sim run {path} {nodes} --out {out}",
            timeout=int(timedelta(seconds=scenario["duration_s"], minutes=10).total_seconds()),
        )
        machine.succeed(f"journalctl -u library-{name} -o short-unix --no-pager > {out}.log")
        assert status in (HELD, BROKEN), f"{name}: skein-sim exited {status}"
        assert 'ending = "elapsed"' in guest_files["text"](machine, f"{out}/run.toml"), name
        verdicts[name] = status
        summary.append(f"## {name} ({nodes or 'its own size'}): {'held' if status == HELD else 'NOT HELD'}\n")
        for row in rows(f"{out}/report/asserts.csv"):
            summary.append(
                f"- {row['assert']} `{row['threshold']}`: {row['verdict']} "
                f"(value {row['value']}, {row['samples']} samples)"
            )
        summary += measured(name, out)
        summary.append("")
        machine.log("\n".join(summary[-12:]))

with subtest("the record"):
    machine.succeed(f"cat > {OUT}/summary.md << 'EOF'\n" + "\n".join(summary) + "\nEOF")
    # copy_from_machine copies through the driver's shared directory, which outlives a run of the driver: a copy left
    # there by an earlier run would take this one inside it.
    machine.succeed(f"rm -rf /tmp/shared/{OUT.rsplit('/', 1)[1]}")
    machine.copy_from_machine(OUT, "")

with subtest("every scenario's asserts held"):
    assert all(status == HELD for status in verdicts.values()), verdicts
