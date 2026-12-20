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
if node.drvPath == flake.drvPath then
  pkgs.runCommand "node-rust-packages" { } ''
    echo "the node's ${node.name} is the flake's: ${node.drvPath}" > $out
  ''
else
  throw "the node's ${node.name} (${node.drvPath}) is not the flake's (${flake.drvPath})"
