#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""CI's jobs (12 §3, ADR-106): the flake's `legacyPackages.<system>.ci.jobs` (nix/flake/ci.nix).

Usage (from the repository root; `nix run .#ci --` runs it with the flake's Python):
    tools/ci.py jobs                      # every job of every system, as ci.yml's build matrix (JSON)
    tools/ci.py build <system> <job>      # what one runner of ci.yml does

`build` evaluates the job and builds only the derivations with an output that is neither in the local store nor in
a binary cache: a cached one is neither built nor downloaded, so a job whose derivations are all cached ends after its
evaluation. Nix's dry run names the outputs it would fetch; if its report cannot be read, every derivation counts as
uncached, which is slower but never skips one. With `GITHUB_STEP_SUMMARY` set, the job's table is appended to it.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys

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


def summary(system: str, job: str, status: dict[str, str]) -> None:
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not path:
        return
    rows = "".join(f"| `{name}` | {state} |\n" for name, state in status.items())
    with open(path, "a", encoding="utf-8") as out:
        out.write(f"### {job} ({system})\n\n| derivation | |\n|---|---|\n{rows}\n")


def build(system: str, job: str) -> int:
    attribute = f"legacyPackages.{system}.ci.jobs.{job}"
    installables = {name: f".#{attribute}.{name}" for name in nix_eval(attribute, DERIVATION_NAMES)}
    # One evaluation of the whole job: stdout lists each installable's outputs, in order; stderr, what Nix would
    # build and fetch.
    command = ["nix", "build", "--dry-run", "--json", "--no-link", *installables.values()]
    dry_run = subprocess.run(command, check=False, capture_output=True, text=True)
    if dry_run.returncode != 0:
        print(dry_run.stderr, file=sys.stderr)
        return dry_run.returncode
    results = json.loads(dry_run.stdout)
    outputs = {name: set(result["outputs"].values()) for name, result in zip(installables, results, strict=True)}
    missing = not_in_store(set().union(*outputs.values())) - fetched(dry_run.stderr)
    status = {name: "uncached" if paths & missing else "cached" for name, paths in outputs.items()}
    summary(system, job, status)
    for name, state in status.items():
        print(f"{state:8} {name}", file=sys.stderr)
    uncached = [installables[name] for name, state in status.items() if state == "uncached"]
    if not uncached:
        return 0
    command = ["nix", "build", "--print-build-logs", "--keep-going", "--no-link", *uncached]
    return subprocess.run(command, check=False).returncode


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
