# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Experiment sim-band-gain (#385, ADR-173): a small T2 made with `skein-sim compare`, dual band against mesh24 alone
on a chain of three hops, each variant once per seed.

Kept in $out/sim-band-gain/:
- runs/<variant>-<seed>/: each run's directory (flows, metrics, events, report);
- runs/<variant>-<seed>.log: its skein-sim journal;
- compared/: the comparison's report (compare.csv, report.md, plots/), and compare.log, what skein-sim said.

Nothing is asserted but that each run ends and the comparison is judged (skein-sim exits 0 or 1, not 2): its verdict
is a record, not a check.

params: runs, each a variant, a seed and its scenario; comparison, the comparison file.
"""

from datetime import timedelta

OUT = "/tmp/sim-band-gain"
# skein-sim's exit statuses (ADR-127, ADR-173): held, not held, the command failed.
HELD, BROKEN = 0, 1

machine.wait_for_unit("multi-user.target")
machine.succeed(f"mkdir -p {OUT}/runs")

runs = []
for run in params["runs"]:
    name = f"{run['variant']}-{run['seed']}"
    out = f"{OUT}/runs/{name}"
    with subtest(f"run {name}: the bulk flow across the chain's three hops"):
        # A unit of its own, as in the VM tests, waited for: its status is skein-sim's.
        status, _ = machine.execute(
            f"systemd-run --wait --collect --unit=band-gain-{name} skein-sim run {run['scenario']} --out {out}",
            timeout=int(timedelta(minutes=10).total_seconds()),
        )
        machine.succeed(f"journalctl -u band-gain-{name} -o short-unix --no-pager > {out}.log")
        assert status in (HELD, BROKEN), f"run {name}: skein-sim exited {status}"
        assert 'ending = "elapsed"' in machine.succeed(f"cat {out}/run.toml"), name
        runs.append(out)

with subtest("the runs compared: dual band's median throughput against mesh24's, by seed"):
    status, _ = machine.execute(
        f"skein-sim compare {params['comparison']} {' '.join(runs)} --out {OUT}/compared > {OUT}/compare.log 2>&1"
    )
    machine.succeed(f"cp {OUT}/compare.log {OUT}/compared/compare.log")
    assert status in (HELD, BROKEN), f"skein-sim compare exited {status}"

with subtest("the record"):
    # copy_from_machine copies through the driver's shared directory (/tmp/shared in the VM), which outlives a run of
    # the driver: a copy left there by an earlier run would take this one inside it.
    machine.succeed(f"rm -rf /tmp/shared/{OUT.rsplit('/', 1)[1]}")
    machine.copy_from_machine(OUT, "")
