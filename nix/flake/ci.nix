# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# CI build sets (12 §3, S1.13): per system, every package, and every check split by whether it needs
# KVM (the NixOS VM tests). ci.yml builds these sets instead of hand-written lists, so a new check
# or package runs in CI without editing the workflow. The two check sets are complements, so
# together they hold every check exactly once. Build one with
# `nix build .#legacyPackages.<system>.ci.<set>`.
{ lib, ... }:
{
  perSystem =
    {
      config,
      pkgs,
      system,
      ...
    }:
    let
      # A plain derivation lists its builder features; a NixOS test hides its derivation and states
      # them in its `requiredFeatures` option.
      needsKvm =
        check:
        builtins.elem "kvm" (check.requiredSystemFeatures or [ ])
        || (check.config.requiredFeatures.kvm or false);
      set = name: derivations: pkgs.linkFarm "ci-${name}-${system}" derivations;
    in
    {
      legacyPackages.ci = {
        checks-no-kvm = set "checks-no-kvm" (lib.filterAttrs (_: check: !needsKvm check) config.checks);
        checks-kvm = set "checks-kvm" (lib.filterAttrs (_: needsKvm) config.checks);
        packages = set "packages" config.packages;
      };
    };
}
