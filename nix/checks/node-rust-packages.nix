# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (S2.03, ADR-099, ADR-221 item 1): the modules build Skein's crates from the configuration's
# nixpkgs. For a system on the flake's nixpkgs, each must be the very derivation of the flake's
# package, which CI builds and pushes to the cache; a difference would rebuild every binary for every
# image. `pairs`: what is compared, each { node, flake }.
{
  pkgs,
  lib,
  pairs,
}:
let
  # The paths are compared, not built: without their context, the check depends on neither
  # derivation, so it evaluates where they are not instantiated (`nix flake check --no-build`).
  drv = package: builtins.unsafeDiscardStringContext package.drvPath;
  differ = lib.filterAttrs (_: pair: drv pair.node != drv pair.flake) pairs;
in
if differ == { } then
  pkgs.runCommand "node-rust-packages" { } ''
    {
    ${lib.concatStrings (
      lib.mapAttrsToList (name: pair: ''
        echo ${lib.escapeShellArg "${name} is the flake's: ${drv pair.node}"}
      '') pairs
    )}
    } > $out
  ''
else
  throw (
    lib.concatStringsSep "; " (
      lib.mapAttrsToList (
        name: pair: "${name} (${drv pair.node}) is not the flake's (${drv pair.flake})"
      ) differ
    )
  )
