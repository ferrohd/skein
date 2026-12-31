# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Experiment sim-library (S2.14a; 08 §2.5, ADR-187): every scenario of the library runs, at `size` nodes if it scales,
at its own size if not, one after the other.

Kept in $out/sim-library/:
- runs/<scenario>/: each run's directory (flows, metrics, events, report);
- runs/<scenario>.log: its skein-sim journal;
- summary.md: each run's verdicts, and what each scenario measures without judging it (ADR-187): when `mesh5` joined
  (cold-start), node 1's route to node 5 and the probe's longest silences (the diamonds), every node's `mesh5` channel
  around the radar (dfs-radar), the CoT each EUD got (grid-walk), and each node's next hop to the chain's last at the
  flow's middle (the chains, ADR-195).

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
