#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""CI's jobs (12 §3, ADR-106, ADR-162): the flake's `legacyPackages.<system>.ci.jobs` (nix/flake/ci.nix).

Usage (from the repository root; `nix run .#ci --` runs it with the flake's Python):
    tools/ci.py jobs                      # every job of every system, as ci.yml's build matrix (JSON)
    tools/ci.py jobs --base <rev>         # as for a pull request: only `checks` and `rust` if only docs changed
    tools/ci.py jobs --uncached-only      # only those with something to build, as on a push to main
    tools/ci.py build <system> <job>      # what one runner of ci.yml does
    tools/ci.py prebuild <system>         # what plan builds before the matrix: `ci.prebuild`, as `build` does

`jobs` lists each job with its derivations as the flake attributes they come from (`ci.installables`, such as
`checks.<system>.<name>`), the slowest evaluations first (`ci.slowFirst`), and those of them that need KVM (`ci.kvm`).
ci.yml hands both lists to `build --installables … --kvm …`, so a runner does not evaluate the grouping again; without
them, `build` evaluates them itself.

With `--base`, as for a pull request, a change of nothing but documentation since that commit (`documentation`) lists
only the jobs that check it (`ci.docsOnly`). With `--uncached-only`, as on a push to main or a manual run, where nobody
waits for plan, `jobs` first dry-runs every derivation of every job as `build` does, each system's on this machine, and
lists only the jobs with one that no binary cache holds or that fails to evaluate, whose run then shows the failure.

`build` evaluates the job's derivations, each in a dry run of its own, and builds only those with an output that is
neither in the local store nor in a binary cache: a cached one is neither built nor downloaded, so a job whose
derivations are all cached ends after its evaluation. Nix's dry run names the outputs it would fetch; if its report
cannot be read, every derivation counts as uncached, which is slower but never skips one. The uncached ones are built
by the derivation paths of their dry runs, so none is evaluated twice. In a job with several KVM checks, each uncached
one is built on its own, one at a time, after the job's other derivations, so no two VM tests share the runner's CPUs.
A derivation that fails to evaluate or to build fails the job after the others are built. With `GITHUB_STEP_SUMMARY`
set, the job's table is appended to it.

`prebuild` does the same for `ci.prebuild`, the derivations every sim VM job shares, which plan builds before the
matrix starts, so that no sim VM job builds them itself.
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
INSTALLABLES = "ci: { inherit (ci) installables slowFirst kvm docsOnly; }"


def nix_eval(attribute: str, apply: str):
    command = ["nix", "eval", "--json", f".#{attribute}", "--apply", apply]
    return json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout)


def name_of(attribute: str) -> str:
    return attribute.rsplit(".", 1)[-1]


def slowest_first(slow_first: list[str]):
    """A sort key for installables: the slowest evaluations (`ci.slowFirst`) first, then by name. With two at a time,
    the longest one starting last would end the job alone."""
    rank = {name: rank for rank, name in enumerate(dict.fromkeys(slow_first))}
    return lambda attribute: (rank.get(name_of(attribute), len(rank)), name_of(attribute), attribute)


def planned(ci: dict) -> dict[str, dict[str, list[str]]]:
    """Each job's installables from the evaluation of `INSTALLABLES`, slowest first, and those of them that need KVM."""
    plans = {}
    for job, attributes in ci["installables"].items():
        ordered = sorted(attributes.values(), key=slowest_first(ci["slowFirst"]))
        plans[job] = {
            "installables": ordered,
            "kvm": [attribute for attribute in ordered if name_of(attribute) in ci["kvm"]],
        }
    return plans


def documentation(path: str) -> bool:
    """Whether a changed file is documentation: anything under `docs/`, and Markdown (`.md`, the files docs-links checks)
    outside `crates/` and `nix/`, where a crate may include it and Nix copies whole directories (patches). Such a file
    reaches a derivation only through the flake's whole source, which docs-links, reuse and treefmt read (checked on
    2026-12-26: no crate includes one, and no Nix file reads `docs/`).

    >>> documentation("docs/adr/0162-ci-fewer-jobs-prebuild-runs-sized-to-the-change.md")
    True
    >>> documentation("docs/plan/figure.png")
    True
    >>> [documentation(path) for path in ["README.md", ".github/pull_request_template.md", "crates.md"]]
    [True, True, True]
    >>> [documentation(path) for path in ["crates/skein-sim/README.md", "nix/pkgs/wmediumd/README.md"]]
    [False, False]
    >>> [documentation(path) for path in ["NOTES.MD", "docs", "tools/ci.py", ".github/workflows/ci.yml"]]
    [False, False, False, False]
    """
    return path.startswith("docs/") or (path.endswith(".md") and not path.startswith(("crates/", "nix/")))


def docs_only(paths: list[str]) -> bool:
    """Whether a change of these files changes nothing but documentation. No change at all does not count: it runs
    every job, which then finds everything cached.

    >>> docs_only(["README.md", "docs/plan/12-execution.md"])
    True
    >>> docs_only(["README.md", "tools/ci.py"])
    False
    >>> docs_only(["crates/skein-sim/notes.md", "docs/notes.md"])  # a file moved out of docs/, under both names
    False
    >>> docs_only([])
    False
    """
    return bool(paths) and all(documentation(path) for path in paths)


def changed_since(base: str) -> list[str]:
    """The files that differ between `base` and HEAD, a renamed one under both names."""
    command = ["git", "diff", "--name-only", "--no-renames", "-z", base, "HEAD"]
    output = subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout
    return [path for path in output.split("\0") if path]


def jobs(uncached_only: bool, base: str | None) -> list[dict[str, object]]:
    systems = nix_eval(
        "legacyPackages", f"systems: builtins.mapAttrs (_: perSystem: ({INSTALLABLES}) perSystem.ci) systems"
    )
    listed = [
        {"system": system, "job": job, **plan}
        for system in sorted(systems)
        for job, plan in planned(systems[system]).items()
    ]
    if base is not None:
        paths = changed_since(base)
        if docs_only(paths):
            print(f"Only documentation changed since {base} ({len(paths)} files): {', '.join(paths)}", file=sys.stderr)
            listed = [job for job in listed if job["job"] in systems[job["system"]]["docsOnly"]]
    if not uncached_only:
        return listed
    # Every job's derivations, each system's on this runner: a dry run needs no machine of the derivation's system.
    slow_first = [name for system in sorted(systems) for name in systems[system]["slowFirst"]]
    attributes = sorted(
        {attribute for job in listed for attribute in job["installables"]}, key=slowest_first(slow_first)
    )
    status, _, seconds = evaluate({attribute: f".#{attribute}" for attribute in attributes})
    for job in listed:
        names = {name_of(attribute): attribute for attribute in job["installables"]}
        report(
            job["system"],
            job["job"],
            {name: status[attribute] for name, attribute in names.items()},
            {name: seconds[attribute] for name, attribute in names.items()},
        )
    # A derivation that fails to evaluate keeps its job, whose run then shows the failure.
    return [job for job in listed if any(status[attribute] != "cached" for attribute in job["installables"])]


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


def report(system: str, job: str, status: dict[str, str], seconds: dict[str, float]) -> None:
    """Prints each derivation's state and evaluation time, and appends them to `GITHUB_STEP_SUMMARY` if set."""
    print(f"{job} ({system}):", file=sys.stderr)
    for name in sorted(status):
        print(f"{status[name]:8} {seconds[name]:5.1f} s  {name}", file=sys.stderr)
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


def build(system: str, job: str, plan: dict[str, list[str]] | None) -> int:
    if plan is None:
        plan = planned(nix_eval(f"legacyPackages.{system}.ci", INSTALLABLES)).get(job)
        if plan is None:
            print(f"ci: {system} has no job {job}", file=sys.stderr)
            return 1
    installables = {name_of(attribute): f".#{attribute}" for attribute in plan["installables"]}
    return realise(system, job, installables, {name_of(attribute) for attribute in plan["kvm"]})


def prebuild(system: str) -> int:
    attribute = f"legacyPackages.{system}.ci.prebuild"
    names = nix_eval(attribute, "builtins.attrNames")
    return realise(system, "prebuild", {name: f".#{attribute}.{name}" for name in names}, set())


def evaluate(installables: dict[str, str]) -> tuple[dict[str, str], dict[str, str], dict[str, float]]:
    """Dry-runs the installables (by key) in their order: each one's state ("cached", "uncached" or "evaluation
    failed"), the derivation of each that evaluated, and each one's evaluation time in seconds."""
    # Evaluation is most of a cached job's time: a process per derivation, several at a time, instead of one
    # evaluating them in turn.
    with ThreadPoolExecutor(max_workers=EVALUATIONS) as pool:
        evaluations = dict(zip(installables, pool.map(dry_run, installables.values()), strict=True))
    derivations: dict[str, str] = {}
    outputs: dict[str, set[str]] = {}
    for key, (run, _) in evaluations.items():
        if run.returncode == 0:
            evaluated = json.loads(run.stdout)[0]
            derivations[key] = evaluated["drvPath"]
            outputs[key] = set(evaluated["outputs"].values())
        else:
            print(run.stderr, file=sys.stderr)
    to_fetch = set().union(*(fetched(run.stderr) for run, _ in evaluations.values()))
    missing = not_in_store(set().union(*outputs.values())) - to_fetch
    status = {
        key: "evaluation failed" if key not in outputs else "uncached" if outputs[key] & missing else "cached"
        for key in installables
    }
    return status, derivations, {key: duration for key, (_, duration) in evaluations.items()}


def realise(system: str, job: str, installables: dict[str, str], kvm: set[str]) -> int:
    """Builds the installables (by name) that no binary cache holds, those named in `kvm` one at a time if several."""
    status, derivations, seconds = evaluate(installables)
    report(system, job, status, seconds)
    uncached = [name for name, state in status.items() if state == "uncached"]
    # Several KVM checks in one job: each in a build of its own, one at a time, after the others, so no two VM tests
    # share the runner's CPUs (ADR-162); a build's dependencies still build in parallel.
    alone = [name for name in uncached if name in kvm] if len(kvm) > 1 else []
    failed = False
    for names in [[name for name in uncached if name not in alone], *([name] for name in alone)]:
        if names:
            # By derivation path, which needs no evaluation: of two dry runs at a time, Nix's evaluation cache kept
            # only one's results (Nix 2.35, local, 2026-12-26).
            paths = [f"{derivations[name]}^*" for name in names]
            command = ["nix", "build", "--print-build-logs", "--keep-going", "--no-link", *paths]
            failed = subprocess.run(command, check=False).returncode != 0 or failed
    return 1 if failed or len(derivations) != len(installables) else 0


def main() -> int:
    parser = argparse.ArgumentParser(
        prog="ci", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    commands = parser.add_subparsers(dest="command", required=True)
    jobs_parser = commands.add_parser("jobs", help="print every job of every system as JSON")
    jobs_parser.add_argument(
        "--uncached-only",
        action="store_true",
        help="only the jobs with a derivation that no binary cache holds or that fails to evaluate",
    )
    jobs_parser.add_argument(
        "--base", help="a pull request's base: if only documentation changed since, only the jobs that check it"
    )
    build_parser = commands.add_parser("build", help="build one job's derivations that no binary cache holds")
    build_parser.add_argument("system")
    build_parser.add_argument("job")
    build_parser.add_argument(
        "--installables",
        type=json.loads,
        help="the job's installables as `jobs` lists them (a JSON list); evaluated if not given",
    )
    build_parser.add_argument(
        "--kvm", type=json.loads, help="those of them that need KVM (a JSON list); goes with --installables"
    )
    prebuild_parser = commands.add_parser("prebuild", help="build what plan builds before the matrix, if uncached")
    prebuild_parser.add_argument("system")
    args = parser.parse_args()
    if args.command == "jobs":
        print(json.dumps(jobs(args.uncached_only, args.base)))
        return 0
    if args.command == "prebuild":
        return prebuild(args.system)
    if (args.installables is None) != (args.kvm is None):
        build_parser.error("--installables and --kvm go together")
    plan = None if args.installables is None else {"installables": args.installables, "kvm": args.kvm}
    return build(args.system, args.job, plan)


if __name__ == "__main__":
    sys.exit(main())
