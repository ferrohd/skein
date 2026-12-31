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
  flow's middle (the chains, ADR-195), each restart's reroute and what became of each restarted node's broadcasts
  (node-churn, ADR-201), and the CoT delivered (dense, T7).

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
DIAMONDS = ("degraded-not-dead", "degraded-not-dead-mesh24", "marginal-link")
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
    # Each node's route table, dump by dump: {originator: next hop}.
    dumps: dict[str, list[tuple[float, dict[str, str]]]] = defaultdict(list)
    for (t, node), group in itertools.groupby(
        rows(f"{run}/metrics/originators.csv"), key=lambda r: (float(r["t_s"]), r["node"])
    ):
        dumps[node].append((t, {r["originator_node"]: r["next_hop_node"] for r in group}))
    arrivals = {
        flow: sorted(float(r["t_s"]) for r in rows(f"{run}/flows/{flow}.csv") if r["event"] == "received")
        for flow in CHURN_PROBES
    }
    lines = [f"- loops (each second and originator, by each node's last dump in it, as `looped`): {loops(dumps)}"]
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
