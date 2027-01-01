# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The eval tests as nix-unit suites (ADR-221 item 4): a case that must fail names its error, where `builtins.tryEval`
# saw only that something failed. nix-unit's flake-parts module runs every suite of a system in `checks.nix-unit`, which
# evaluates the flake again in the sandbox from the inputs below (nix-unit has no network there), with nixpkgs'
# nix-unit. The suites read the x86_64 reference node, as the eval tests did (checks.nix).
{ inputs, lib, ... }:
{
  imports = [ inputs.nix-unit.modules.flake.default ];

  perSystem =
    {
      pkgs,
      callTest,
      system,
      ...
    }:
    let
      # A suite file is a function of what it takes, called as the other tests are (tests.nix); callPackage's
      # `override` is no test.
      suite =
        file:
        removeAttrs (callTest file { }) [
          "override"
          "overrideDerivation"
        ];
    in
    {
      nix-unit = {
        package = pkgs.nix-unit;
        # Every input the flake's evaluation reads: flake-parts' modules (git-hooks', treefmt-nix', nix-unit's) and
        # the crane build the reference node's packages come from.
        inputs = {
          inherit (inputs)
            nixpkgs
            flake-parts
            crane
            rust-overlay
            treefmt-nix
            git-hooks
            nix-unit
            ;
        };
        tests = lib.optionalAttrs (system == "x86_64-linux") {
          eval-crates = suite ../tests/eval/crates.nix;
          eval-disabled = suite ../tests/eval/disabled.nix;
          eval-options = suite ../tests/eval/options.nix;
          eval-pending = suite ../tests/eval/pending.nix;
          eval-platforms = suite ../tests/eval/platforms.nix;
          eval-profiles-readonly = suite ../tests/eval/profiles-readonly.nix;
          regulatory-checks = suite ../tests/regulatory;
        };
      };
    };
}
