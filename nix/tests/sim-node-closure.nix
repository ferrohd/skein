# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (S1.12): reports the closure of the sim-node system (store paths, apparent size), the baseline
# S2.15 trims against its memory target (12 §5). No budget: the plan sets none. Containers share
# simhost's store, so this is what N sim nodes add to it once, not N times.
{ pkgs, nixosConfiguration }:
let
  closure = pkgs.closureInfo { rootPaths = [ nixosConfiguration.config.system.build.toplevel ]; };
in
pkgs.runCommand "sim-node-closure" { } ''
  paths=$(wc -l < ${closure}/store-paths)
  bytes=$(xargs du -sbc < ${closure}/store-paths | tail -n 1 | cut -f 1)
  report="sim-node closure: $paths store paths, $((bytes / 1048576)) MiB"
  echo "$report"
  echo "$report" > $out
''
