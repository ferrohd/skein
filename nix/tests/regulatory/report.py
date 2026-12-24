# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check regulatory-checks (S1.03; T8, T28): the verdict of every case of cases.nix on each layer (the pure functions
of nix/lib/regulatory.nix, the profile type alone and, for etsi, a full NixOS evaluation), and the frequency vectors.

Usage: report.py <regulatory-report.json written by default.nix: {results, helpers}>
"""

import json
import sys
from pathlib import Path

report = json.loads(Path(sys.argv[1]).read_text())
failures = 0


def verdict(c):
    want = sorted(c["expect"])
    problems = []
    u = c["unit"]
    if not u["ok"]:
        problems.append("unit: evaluation error")
    elif sorted(u["value"]) != want:
        problems.append(f"unit: failed {sorted(u['value'])}, want {want}")
    if c["typeRejected"] and c["typesAccept"]:
        problems.append("types: expected the profile type to reject the value")
    elif not c["typeRejected"] and not c["typesAccept"]:
        problems.append("types: the profile type rejects the value")
    m = c["module"]
    if m is not None:
        f = m["failed"]
        # A value the types reject may pass every check (expect [ ]): then the assertions, which
        # never read it, evaluate, and only the system's evaluation fails.
        if c["typeRejected"]:
            if m["evaluates"] or (want and f["ok"]):
                problems.append("module: expected the option types to reject the value")
        elif not want:
            if not m["evaluates"]:
                problems.append("module: valid case does not evaluate")
            if not f["ok"] or f["value"] != []:
                problems.append(f"module: unexpected assertions {f['value']}")
        else:
            if m["evaluates"]:
                problems.append("module: invalid case evaluates")
            if not f["ok"]:
                problems.append("module: assertions do not evaluate (type error?)")
            elif sorted(f["value"]) != want:
                problems.append(f"module: failed {sorted(f['value'])}, want {want}")
    return problems


width = max(len(c["name"]) for c in report["results"])
for c in report["results"]:
    problems = verdict(c)
    layer = "unit+types" if c["module"] is None else "unit+types+module"
    if c["typeRejected"]:
        expected = f"type error, checks {sorted(c['expect']) or 'pass'}"
    else:
        expected = sorted(c["expect"]) or "valid"
    status = "FAIL" if problems else "ok"
    print(f"{status:4} {c['name']:{width}}  {layer:17} expect {expected}")
    for p in problems:
        print(f"       {p}")
    failures += bool(problems)

for h in report["helpers"]:
    ok = h["got"] == h["want"]
    print(f"{'ok' if ok else 'FAIL':4} {h['name']}: {h['got']['lo']}–{h['got']['hi']} MHz")
    failures += not ok

print(f"{len(report['results'])} cases, {len(report['helpers'])} frequency vectors, {failures} failures")
sys.exit(1 if failures else 0)
