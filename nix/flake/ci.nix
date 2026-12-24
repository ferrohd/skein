# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# CI jobs (12 §3, ADR-106): per system, every package and every check, grouped into the jobs of
# `legacyPackages.<system>.ci.jobs`. ci.yml runs each job on a runner of its own and builds only
# what no binary cache holds (`nix run .#ci`, tools/ci.py), so a new check or package runs without
# editing the workflow.
# - A check that needs KVM (a NixOS VM test) is a job of its own: VM tests share no runner's CPUs.
# - `jobName` gives the Rust checks two jobs and the eval and assertion tests one; every other
#   check joins the job `checks`.
# - aarch64-linux builds the packages and the checks whose result can differ by architecture: its
#   runners have no KVM (actions/runner-images#14062), and x86_64-linux builds the
#   `archIndependent` checks once.
{
  self,
  lib,
  config,
  ...
}:
let
  inherit (config) systems;
in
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

      primary = system == "x86_64-linux";
      # The Rust tests compile and run code, the lints and docs only read it: each job shares a
      # dependency build. The eval and assertion tests (`eval-*` and these) evaluate NixOS systems:
      # two thirds of the other checks' evaluation on a runner (CI run 50908050680, 2026-12-21).
      jobOf = {
        cargo-nextest = "rust-tests";
        cargo-doctest = "rust-tests";
        cargo-doctest-codes = "rust-tests";
        cargo-clippy = "rust-lints";
        cargo-doc = "rust-lints";
        regulatory-checks = "eval-tests";
      };
      # The same result on every architecture: formatting, lints, docs, licences, repository rules,
      # and the dev shell (nobody develops on aarch64 yet).
      archIndependent = [
        "treefmt"
        "cargo-clippy"
        "cargo-doc"
        "cargo-deny"
        "rust-version"
        "workspace-deps"
        "crate-deps"
        "devshell"
        "docs-links"
        "reuse"
        "wpa-supplicant-patches"
        "header-numbers"
      ];
      builtHere = name: check: primary || !(needsKvm check || lib.elem name archIndependent);
      # batman-adv & co. are checks so that `nix flake check` builds them; CI builds them as packages.
      isPackage = name: check: (config.packages.${name} or null) == check;
      jobName =
        name: check:
        if needsKvm check then
          name
        else
          jobOf.${name} or (if lib.hasPrefix "eval-" name then "eval-tests" else "checks");

      # The outputs no job builds but `nix flake check` evaluates, and the experiments, which nothing
      # else does (experiments.nix): evaluating this check evaluates them, so an error in one fails
      # the job. Its own output names none of them, so it stays cached when they change.
      flake-outputs = lib.foldr builtins.seq (pkgs.writeText "flake-outputs-evaluated" "") (
        map (host: host.config.system.build.toplevel.drvPath) (lib.attrValues self.nixosConfigurations)
        ++ lib.concatMap (
          s:
          map (drv: drv.drvPath) (
            [ self.formatter.${s} ]
            ++ lib.attrValues self.devShells.${s}
            ++ lib.attrValues self.legacyPackages.${s}.experiments
          )
          ++ map (app: app.program) (lib.attrValues self.apps.${s})
        ) systems
      );

      checks = lib.filterAttrs (name: check: builtHere name check && !isPackage name check) config.checks;
      grouped = lib.mapAttrs (_: lib.listToAttrs) (
        lib.groupBy (check: jobName check.name check.value) (lib.attrsToList checks)
      );
      # flake-outputs joins `checks` by name: grouping looks at a check's value, which for this one is
      # the evaluation of every output it names, in every process that evaluates a job.
      jobs = grouped // {
        inherit (config) packages;
        checks = grouped.checks or { } // lib.optionalAttrs primary { inherit flake-outputs; };
      };
    in
    {
      legacyPackages.ci.jobs = lib.mapAttrs (_: lib.recurseIntoAttrs) jobs;

      apps.ci = {
        program = lib.getExe (
          pkgs.writeShellApplication {
            name = "ci";
            runtimeInputs = [ pkgs.python3 ];
            text = ''exec python3 ${../../tools/ci.py} "$@"'';
          }
        );
        meta.description = "List CI's jobs, or build one job's derivations that no binary cache holds";
      };
    };
}
