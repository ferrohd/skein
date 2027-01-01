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
    python3 ${./regdb-dfs.py} regdb/*/db.txt ${table} "$version"
    touch $out
  ''
