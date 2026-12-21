#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""CI's jobs (12 §3, ADR-106): the flake's `legacyPackages.<system>.ci.jobs` (nix/flake/ci.nix).

Usage (from the repository root; `nix run .#ci --` runs it with the flake's Python):
    tools/ci.py jobs                      # every job of every system, as ci.yml's build matrix (JSON)
    tools/ci.py build <system> <job>      # what one runner of ci.yml does

`build` evaluates the job's derivations, each in a dry run of its own, and builds only those with an output that is
neither in the local store nor in a binary cache: a cached one is neither built nor downloaded, so a job whose
derivations are all cached ends after its evaluation. Nix's dry run names the outputs it would fetch; if its report
cannot be read, every derivation counts as uncached, which is slower but never skips one. A derivation that fails to
evaluate fails the job after the others are built. With `GITHUB_STEP_SUMMARY` set, the job's table is appended to it.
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
JOB_NAMES = "systems: builtins.mapAttrs (_: perSystem: builtins.attrNames perSystem.ci.jobs) systems"
DERIVATION_NAMES = 'job: builtins.attrNames (removeAttrs job [ "recurseForDerivations" ])'


def nix_eval(attribute: str, apply: str):
    command = ["nix", "eval", "--json", f".#{attribute}", "--apply", apply]
    return json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout)


def jobs() -> list[dict[str, str]]:
    names = nix_eval("legacyPackages", JOB_NAMES)
    return [{"system": system, "job": job} for system in sorted(names) for job in names[system]]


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
    rows = "".join(f"| `{name}` | {state} | {seconds[name]:.1f} s |\n" for name, state in status.items())
    with open(path, "a", encoding="utf-8") as out:
        out.write(f"### {job} ({system})\n\n| derivation | | evaluation |\n|---|---|---|\n{rows}\n")


def dry_run(installable: str) -> tuple[subprocess.CompletedProcess[str], float]:
    """Evaluates the installable: stdout holds its outputs (JSON), stderr what Nix would build and fetch. Returns the
    run and its duration in seconds."""
    command = ["nix", "build", "--dry-run", "--json", "--no-link", installable]
    start = time.monotonic()
    run = subprocess.run(command, check=False, capture_output=True, text=True)
    return run, time.monotonic() - start


def build(system: str, job: str) -> int:
    attribute = f"legacyPackages.{system}.ci.jobs.{job}"
    installables = {name: f".#{attribute}.{name}" for name in nix_eval(attribute, DERIVATION_NAMES)}
    # Evaluation is most of a cached job's time: a process per derivation, several at a time, instead of one
    # evaluating them in turn.
    with ThreadPoolExecutor(max_workers=EVALUATIONS) as pool:
        evaluations = dict(zip(installables, pool.map(dry_run, installables.values()), strict=True))
    outputs: dict[str, set[str]] = {}
    for name, (run, _) in evaluations.items():
        if run.returncode == 0:
            outputs[name] = set(json.loads(run.stdout)[0]["outputs"].values())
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
    for name, state in status.items():
        print(f"{state:8} {seconds[name]:5.1f} s  {name}", file=sys.stderr)
    uncached = [installables[name] for name, state in status.items() if state == "uncached"]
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
    args = parser.parse_args()
    if args.command == "jobs":
        print(json.dumps(jobs()))
        return 0
    return build(args.system, args.job)


if __name__ == "__main__":
    sys.exit(main())
