# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (S1.03, ADR-072): the DFS ranges per regdomain in nix/lib/regulatory.nix (used by A7) are
# exactly the DFS-flagged rules of the pinned stock wireless-regdb (db.txt).
{ pkgs, lib }:
let
  regulatory = import ../lib/regulatory.nix { inherit lib; };
  table = pkgs.writeText "dfs-ranges.json" (builtins.toJSON regulatory.dfsRanges);
in
pkgs.runCommand "regdb-dfs"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    inherit (pkgs.wireless-regdb) src version;
  }
  ''
    mkdir regdb
    tar -xf "$src" -C regdb
    python3 - regdb/*/db.txt ${table} "$version" <<'PY'
    import json, re, sys

    db, table, version = sys.argv[1:]
    rule = re.compile(r"^\(\s*([\d.]+)\s*-\s*([\d.]+)\s*@[^)]*\)\s*,\s*\([^)]*\)(.*)$")
    dfs, rules, country = {}, {}, None
    for raw in open(db, encoding="utf-8"):
        line = raw.split("#", 1)[0].rstrip()
        if not line:
            continue
        m = re.match(r"^country ([A-Z0-9]{2}):", line)
        if m:
            country = m.group(1)
            dfs[country], rules[country] = [], 0
            continue
        if not line[0].isspace():
            country = None  # e.g. wmmrule blocks
            continue
        r = rule.match(line.strip())
        if country and r:
            rules[country] += 1
            flags = [f.strip() for f in r.group(3).split(",") if f.strip()]
            if "DFS" in flags:
                dfs[country].append([float(r.group(1)), float(r.group(2))])

    want = json.load(open(table))
    bad = 0
    for cc, ranges in sorted(want.items()):
        exp = [[float(x["lo"]), float(x["hi"])] for x in ranges]
        got = dfs.get(cc)
        if not rules.get(cc):
            print(f"FAIL {cc}: no rules parsed from wireless-regdb {version}")
            bad += 1
        elif got != exp:
            print(f"FAIL {cc}: table {exp} != wireless-regdb {version} {got}")
            bad += 1
        else:
            print(f"ok   {cc}: DFS ranges {got} match wireless-regdb {version}")
    sys.exit(1 if bad else 0)
    PY
    touch $out
  ''
