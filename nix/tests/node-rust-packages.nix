# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (S2.03, ADR-099): nixosModules.skein builds Skein's crates from the configuration's nixpkgs.
# For a node on the flake's nixpkgs, that must be the very derivation of the flake's package, which
# CI builds and pushes to the cache; a difference would rebuild every binary for every image.
{
  pkgs,
  node,
  flake,
}:
let
  # The paths are compared, not built: without their context, the check depends on neither
  # derivation, so it evaluates where they are not instantiated (`nix flake check --no-build`).
  nodeDrv = builtins.unsafeDiscardStringContext node.drvPath;
  flakeDrv = builtins.unsafeDiscardStringContext flake.drvPath;
in
if nodeDrv == flakeDrv then
  pkgs.runCommand "node-rust-packages" { } ''
    echo "the node's ${node.name} is the flake's: ${nodeDrv}" > $out
  ''
else
  throw "the node's ${node.name} (${nodeDrv}) is not the flake's (${flakeDrv})"
