#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""CI's jobs (12 §3, ADR-106): the flake's `legacyPackages.<system>.ci.jobs` (nix/flake/ci.nix).

Usage (from the repository root; `nix run .#ci --` runs it with the flake's Python):
    tools/ci.py jobs                      # every job of every system, as ci.yml's build matrix (JSON)
    tools/ci.py build <system> <job>      # what one runner of ci.yml does

`jobs` lists each job with its derivations as the flake attributes they come from (`ci.installables`, such as
`checks.<system>.<name>`), the slowest evaluations first (`ci.slowFirst`). ci.yml hands a job's list to `build
--installables`, so a runner does not evaluate the grouping again; without it, `build` evaluates the list itself.

`build` evaluates the job's derivations, each in a dry run of its own, and builds only those with an output that is
neither in the local store nor in a binary cache: a cached one is neither built nor downloaded, so a job whose
derivations are all cached ends after its evaluation. Nix's dry run names the outputs it would fetch; if its report
cannot be read, every derivation counts as uncached, which is slower but never skips one. The uncached ones are built
by the derivation paths of their dry runs, so none is evaluated twice. A derivation that fails to evaluate fails the
job after the others are built. With `GITHUB_STEP_SUMMARY` set, the job's table is appended to it.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

# Evaluations at a time. On GitHub's 4-vCPU runners, the checks job took as long with four as with two, each
# evaluation slower (CI runs 50908029128 and 50908050680, 2026-12-21); two hold half the memory, at 1.3–3 GiB each.
EVALUATIONS = 2
INSTALLABLES = "ci: { inherit (ci) installables slowFirst; }"


def nix_eval(attribute: str, apply: str):
    command = ["nix", "eval", "--json", f".#{attribute}", "--apply", apply]
    return json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout)


def in_order(ci: dict) -> dict[str, list[str]]:
    """Each job's installables from the evaluation of `INSTALLABLES`: the slowest evaluations first, then by name.
    With two at a time, the longest one starting last would end the job alone."""
    first = {name: rank for rank, name in enumerate(ci["slowFirst"])}
    return {
        job: [names[name] for name in sorted(names, key=lambda name: (first.get(name, len(first)), name))]
        for job, names in ci["installables"].items()
    }


def jobs() -> list[dict[str, object]]:
    systems = nix_eval(
        "legacyPackages", f"systems: builtins.mapAttrs (_: perSystem: ({INSTALLABLES}) perSystem.ci) systems"
    )
    return [
        {"system": system, "job": job, "installables": installables}
        for system in sorted(systems)
        for job, installables in in_order(systems[system]).items()
    ]


def fetched(dry_run_report: str) -> set[str]:
    """The store paths a dry run would fetch: Nix prints a header such as "these 7 paths will be fetched (…):",
    then one path per indented line."""
    paths: set[str] = set()
    listing = False
    for line in dry_run_report.splitlines():
        if line.startswith("  "):
            if listing:
                paths.add(line.strip())
        else:
            listing = "will be fetched" in line
    return paths


def not_in_store(paths: set[str]) -> set[str]:
    command = ["nix-store", "--check-validity", "--print-invalid", *sorted(paths)]
    return set(subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout.split())


def summary(system: str, job: str, status: dict[str, str], seconds: dict[str, float]) -> None:
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not path:
        return
    rows = "".join(f"| `{name}` | {status[name]} | {seconds[name]:.1f} s |\n" for name in sorted(status))
    with open(path, "a", encoding="utf-8") as out:
        out.write(f"### {job} ({system})\n\n| derivation | | evaluation |\n|---|---|---|\n{rows}\n")


def dry_run(installable: str) -> tuple[subprocess.CompletedProcess[str], float]:
    """Evaluates the installable: stdout holds its derivation and outputs (JSON), stderr what Nix would build and
    fetch. Returns the run and its duration in seconds."""
    command = ["nix", "build", "--dry-run", "--json", "--no-link", installable]
    start = time.monotonic()
    run = subprocess.run(command, check=False, capture_output=True, text=True)
    return run, time.monotonic() - start


def build(system: str, job: str, attributes: list[str] | None) -> int:
    if attributes is None:
        attributes = in_order(nix_eval(f"legacyPackages.{system}.ci", INSTALLABLES)).get(job)
        if attributes is None:
            print(f"ci: {system} has no job {job}", file=sys.stderr)
            return 1
    installables = {attribute.rsplit(".", 1)[-1]: f".#{attribute}" for attribute in attributes}
    # Evaluation is most of a cached job's time: a process per derivation, several at a time, instead of one
    # evaluating them in turn.
    with ThreadPoolExecutor(max_workers=EVALUATIONS) as pool:
        evaluations = dict(zip(installables, pool.map(dry_run, installables.values()), strict=True))
    derivations: dict[str, str] = {}
    outputs: dict[str, set[str]] = {}
    for name, (run, _) in evaluations.items():
        if run.returncode == 0:
            evaluated = json.loads(run.stdout)[0]
            derivations[name] = evaluated["drvPath"]
            outputs[name] = set(evaluated["outputs"].values())
        else:
            print(run.stderr, file=sys.stderr)
    to_fetch = set().union(*(fetched(run.stderr) for run, _ in evaluations.values()))
    missing = not_in_store(set().union(*outputs.values())) - to_fetch
    status = {
        name: "evaluation failed" if name not in outputs else "uncached" if outputs[name] & missing else "cached"
        for name in installables
    }
    seconds = {name: duration for name, (_, duration) in evaluations.items()}
    summary(system, job, status, seconds)
    for name in sorted(status):
        print(f"{status[name]:8} {seconds[name]:5.1f} s  {name}", file=sys.stderr)
    # By derivation path, which needs no evaluation: of two dry runs at a time, Nix's evaluation cache kept only one's
    # results (Nix 2.35, local, 2026-12-26).
    uncached = [f"{derivations[name]}^*" for name, state in status.items() if state == "uncached"]
    if uncached:
        command = ["nix", "build", "--print-build-logs", "--keep-going", "--no-link", *uncached]
        if subprocess.run(command, check=False).returncode != 0:
            return 1
    return 0 if len(outputs) == len(installables) else 1


def main() -> int:
    parser = argparse.ArgumentParser(
        prog="ci", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("jobs", help="print every job of every system as JSON")
    build_parser = commands.add_parser("build", help="build one job's derivations that no binary cache holds")
    build_parser.add_argument("system")
    build_parser.add_argument("job")
    build_parser.add_argument(
        "--installables",
        type=json.loads,
        help="the job's installables as `jobs` lists them (a JSON list); evaluated if not given",
    )
    args = parser.parse_args()
    if args.command == "jobs":
        print(json.dumps(jobs()))
        return 0
    return build(args.system, args.job, args.installables)


if __name__ == "__main__":
    sys.exit(main())
