# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Report (S1.12; ADR-221 item 2, nix/flake/reports.nix): the closure of the sim-node system (store
# paths, apparent size), the baseline S2.15b trims against its memory target (12 §5). No budget: the
# plan sets none, so it is no check. Containers share simhost's store, so this is what N sim nodes
# add to it once, not N times.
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
