# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Experiment sim-chain-k (S2.14b, ADR-195; T2, ADR-173): the library's chain-k comparison, dual band against mesh24
alone on a chain of `size` - 1 hops, each variant once per seed.

Kept in $out/sim-chain-k/:
- runs/<variant>-<seed>/: each run's directory (flows, metrics, events, report);
- runs/<variant>-<seed>.log: its skein-sim journal;
- compared/: the comparison's report (compare.csv, report.md, plots/), and compare.log, what skein-sim said;
- summary.md: each run's median throughput and each node's next hop to the chain's last at the flow's middle.

Nothing is asserted but that each run ends and the comparison is judged (skein-sim exits 0 or 1, not 2): its verdict
is a record, not a check. A seed's run is of a copy of the variant's file with that seed, its name kept, so the
comparison puts it in its variant (ADR-173).

params: size, seeds, sim (the library's directory: scenarios/ and comparisons/), guest_files (guest_files.py, which
reads a file whole).
"""

import runpy
import tomllib
from datetime import timedelta
from pathlib import Path

guest_files = runpy.run_path(params["guest_files"])

OUT = "/tmp/sim-chain-k"
SIM = Path(params["sim"])
SIZE: int = params["size"]
COMPARISON = SIM / "comparisons" / "chain-k.toml"
# skein-sim's exit statuses (ADR-127, ADR-173): held, not held, the command failed.
HELD, BROKEN = 0, 1
# The flow's middle, as the comparison's window (100–145 s) has it.
MIDDLE_S = 120.0

comparison = tomllib.loads(COMPARISON.read_text())
variants = {name: (COMPARISON.parent / v["scenario"]).resolve() for name, v in comparison["variants"].items()}

machine.wait_for_unit("multi-user.target")
machine.succeed(f"mkdir -p {OUT}/runs {OUT}/scenarios")

summary = [f"# sim-chain-k at {SIZE} nodes ({SIZE - 1} hops)\n"]
runs = []
for seed in params["seeds"]:
    for variant, scenario in variants.items():
        name = f"{variant}-{seed}"
        out = f"{OUT}/runs/{name}"
        copy = f"{OUT}/scenarios/{name}.toml"
        with subtest(f"run {name}: the bulk flow across the chain"):
            # The library's file with this seed: the one line `seed = 1` the chain's files have.
            assert (scenario.read_text().count("\nseed = 1\n")) == 1, scenario
            machine.succeed(f"sed 's/^seed = 1$/seed = {seed}/' {scenario} > {copy}")
            # A unit of its own, as in the VM tests, waited for: its status is skein-sim's.
            status, _ = machine.execute(
                f"systemd-run --wait --collect --unit=chain-k-{name} skein-sim run {copy} --nodes {SIZE} --out {out}",
                timeout=int(timedelta(minutes=10).total_seconds()),
            )
            machine.succeed(f"journalctl -u chain-k-{name} -o short-unix --no-pager > {out}.log")
            assert status in (HELD, BROKEN), f"run {name}: skein-sim exited {status}"
            assert 'ending = "elapsed"' in guest_files["text"](machine, f"{out}/run.toml"), name
            runs.append(out)
            carries = [
                row for row in guest_files["rows"](machine, f"{out}/report/asserts.csv") if row["assert"] == "carries"
            ]
            # Each node's first route to the chain's last from the flow's middle on.
            hops: dict[int, str] = {}
            for row in guest_files["rows"](machine, f"{out}/metrics/originators.csv"):
                if row["originator_node"] == str(SIZE) and float(row["t_s"]) >= MIDDLE_S:
                    hops.setdefault(int(row["node"]), f"{row['node']}->{row['next_hop_node']}/{row['band']}")
            summary.append(f"## {name}\n")
            summary += [f"- carries: median {row['value']} Mb/s ({row['verdict']})" for row in carries]
            summary.append(
                f"- next hops to node {SIZE} at {MIDDLE_S:.0f} s: {', '.join(hops[n] for n in sorted(hops))}\n"
            )

with subtest("the runs compared: dual band's median throughput against mesh24's, by seed"):
    status, _ = machine.execute(
        f"skein-sim compare {COMPARISON} {' '.join(runs)} --out {OUT}/compared > {OUT}/compare.log 2>&1"
    )
    machine.succeed(f"cp {OUT}/compare.log {OUT}/compared/compare.log")
    assert status in (HELD, BROKEN), f"skein-sim compare exited {status}"
    summary.append(f"## The comparison: {'held' if status == HELD else 'NOT HELD'}\n")
    summary.append(guest_files["text"](machine, f"{OUT}/compared/compare.csv"))

with subtest("the record"):
    machine.succeed(f"cat > {OUT}/summary.md << 'EOF'\n" + "\n".join(summary) + "\nEOF")
    # copy_from_machine copies through the driver's shared directory (/tmp/shared in the VM), which outlives a run of
    # the driver: a copy left there by an earlier run would take this one inside it.
    machine.succeed(f"rm -rf /tmp/shared/{OUT.rsplit('/', 1)[1]}")
    machine.copy_from_machine(OUT, "")
