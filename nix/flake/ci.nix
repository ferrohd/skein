# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# CI jobs (12 §3, ADR-106, ADR-162): per system, every package and every check, grouped into the
# jobs of `legacyPackages.<system>.ci.jobs`. ci.yml runs each job on a runner of its own and builds
# only what no binary cache holds (`nix run .#ci`, tools/ci.py), so a new check or package runs
# without editing the workflow.
# - A check that needs KVM (a NixOS VM test) is a job of its own unless `jobOf` puts it into a
#   group, whose KVM checks (`ci.kvm`) tools/ci.py builds one at a time: VM tests share no
#   runner's CPUs.
# - On x86_64-linux, `jobOf` gives the Rust checks one job, and `jobName` the eval and assertion
#   tests another; every other check and the packages join the job `checks`.
# - aarch64-linux builds the packages and the checks whose result can differ by architecture, in
#   one job: its runners have no KVM (actions/runner-images#14062), and x86_64-linux builds the
#   `archIndependent` checks once.
# - `ci.installables` names each job's derivations by the flake attributes they come from, which
#   plan evaluates once and hands to the runners: their dry runs evaluate each check alone, not the
#   grouping.
# - plan builds what no binary cache holds of `ci.prebuild` before the matrix starts, so the sim
#   VM jobs find it cached.
{
  self,
  lib,
  config,
  ...
}:
let
  inherit (config) systems;
  # checks.nix's option.
  inherit (config.skein) packageChecks;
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
      # The Rust checks share the toolchain and the development dependency build, and cargo-deny and
      # treefmt need the toolchain: rust-tests and rust-lints each downloaded the dependency build
      # (730 MiB), and checks the toolchain (1.3–1.7 GiB; ADR-162). The VM tests that do not depend
      # on the crates were cached in 153–164 of 165 PR runs (ADR-162): one runner instead of five.
      # The eval and assertion tests (`eval-*` and these) evaluate NixOS systems: two thirds of the
      # other checks' evaluation on a runner (CI run 50908050680, 2026-12-21).
      jobOf =
        lib.genAttrs [
          "cargo-nextest"
          "cargo-doctest"
          "cargo-doctest-codes"
          "cargo-clippy"
          "cargo-doc"
          "cargo-features"
          "cargo-deny"
          "public-api-foreign"
          "treefmt"
        ] (_: "rust")
        // lib.genAttrs [
          "vm-smoke"
          "vm-kernel"
          "vm-batman"
          "vm-wpa-supplicant"
          "vm-simhost"
        ] (_: "vm-platform")
        // {
          # The eval tests' nix-unit suites (ADR-221 item 4, nix-unit.nix).
          nix-unit = "eval-tests";
        };
      # The same result on every architecture: formatting, lints, docs, licences, repository rules,
      # tools/ci.py's doctests, and the dev shell (nobody develops on aarch64 yet).
      archIndependent = [
        "treefmt"
        "cargo-clippy"
        "cargo-doc"
        "cargo-features"
        "cargo-deny"
        "public-api-foreign"
        "rust-version"
        "crate-deps"
        "test-util-dev-only"
        "passphrase-binaries"
        "devshell"
        "docs-links"
        "reuse"
        "wpa-supplicant-patches"
        "header-numbers"
        "ci-tool"
        # Its suites read the x86_64 reference node; aarch64's are empty (nix-unit.nix).
        "nix-unit"
      ];
      builtHere = name: check: primary || !(needsKvm check || lib.elem name archIndependent);
      # batman-adv & co. are checks so that `nix flake check` builds them; CI builds them as packages.
      # By name (checks.nix): comparing the derivations forced their outPaths. A name that is no
      # package stays a check, so it is still built.
      isPackage = name: lib.elem name packageChecks && config.packages ? ${name};
      jobName =
        name: check:
        jobOf.${name} or (
          if needsKvm check then
            name
          else if lib.hasPrefix "eval-" name then
            "eval-tests"
          else
            "checks"
        );

      # The outputs no job builds but `nix flake check` evaluates, and the experiments and reports,
      # which nothing else does (experiments.nix, reports.nix): evaluating this check evaluates them,
      # so an error in one fails the job. Its own output names none of them, so it stays cached when
      # they change.
      flake-outputs = lib.foldr builtins.seq (pkgs.writeText "flake-outputs-evaluated" "") (
        map (host: host.config.system.build.toplevel.drvPath) (lib.attrValues self.nixosConfigurations)
        ++ lib.concatMap (
          s:
          map (drv: drv.drvPath) (
            [ self.formatter.${s} ]
            ++ lib.attrValues self.devShells.${s}
            ++ lib.attrValues self.legacyPackages.${s}.experiments
            ++ lib.attrValues self.legacyPackages.${s}.reports
          )
          ++ map (app: app.program) (lib.attrValues self.apps.${s})
        ) systems
      );

      checks = lib.filterAttrs (name: check: builtHere name check && !isPackage name) config.checks;
      # A job holds checks and packages by name: a check named like a package, and not one of
      # `packageChecks`, would hide one of them.
      clashes = lib.attrNames (lib.intersectAttrs config.packages checks);
      grouped = lib.mapAttrs (_: lib.listToAttrs) (
        lib.groupBy (check: jobName check.name check.value) (lib.attrsToList checks)
      );
      # The packages join `checks`, so sim-scenarios, which runs skein-sim, finds it built on the
      # same runner (#581). flake-outputs joins it by name:
      # grouping looks at a check's value, which for this one is the evaluation of every output it
      # names.
      jobs =
        assert lib.assertMsg (clashes == [ ]) "ci.nix: checks named like a package: ${toString clashes}";
        if primary then
          grouped
          // {
            checks = grouped.checks or { } // config.packages // { inherit flake-outputs; };
          }
        else
          { aarch64 = checks // config.packages; };
      # Each job's derivations as the flake attributes they come from. A dry run of
      # `ci.jobs.<job>.<name>` evaluated the grouping too, every VM test and the packages' outPaths
      # included: rust-version's took 1.1 s instead of 0.2 s (local, 2026-12-26).
      attribute =
        name:
        if config.packages ? ${name} then
          "packages.${system}.${name}"
        else if name == "flake-outputs" then
          "legacyPackages.${system}.ci.flake-outputs"
        else
          "checks.${system}.${name}";
      installables = lib.mapAttrs (_: lib.mapAttrs (name: _: attribute name)) jobs;
    in
    {
      legacyPackages.ci = {
        jobs = lib.mapAttrs (_: lib.recurseIntoAttrs) jobs;
        inherit installables flake-outputs;
        # The KVM checks, which tools/ci.py builds one at a time where a job holds several.
        kvm = lib.attrNames (lib.filterAttrs (_: needsKvm) checks);
        # The jobs a pull request that changes only documentation runs (ADR-162): those holding the
        # checks that read the whole tree, docs-links and reuse (`checks`) and treefmt (`rust`, whose
        # Rust checks stay cached), so a file of another kind added under `docs/` is still formatted.
        docsOnly = lib.optionals primary [
          "checks"
          "rust"
        ];
        # What every sim VM job needs, which plan builds before the matrix starts (ADR-162): each
        # compiled skein-sim itself (77–129 s, CI run 51923660946).
        prebuild = lib.optionalAttrs primary {
          inherit (config.packages) skein-sim;
          sim-node = self.nixosConfigurations.sim-node.config.system.build.toplevel;
        };
        # The slowest evaluations, which a job starts first (CI run 51925018944: regulatory-checks
        # 45 s, eval-pending 38 s, flake-outputs 34 s, eval-profiles-readonly 23 s, eval-options 19 s;
        # nix-unit's build evaluates all those suites now, in 36 s locally, 2027-01-01).
        slowFirst = [
          "nix-unit"
          "flake-outputs"
        ];
      };

      apps.ci = {
        program = lib.getExe (
          pkgs.writeShellApplication {
            name = "ci";
            runtimeInputs = [ pkgs.python3 ];
            text = ''exec python3 ${../../tools/ci.py} "$@"'';
          }
        );
        meta.description = "List CI's jobs, or build what no binary cache holds of one job or of plan's prebuild";
      };
      # tools/ci.py's doctests, the docs-only classification of changed files among them (ADR-162).
      checks.ci-tool = pkgs.runCommand "ci-tool" { nativeBuildInputs = [ pkgs.python3 ]; } ''
        cp ${../../tools/ci.py} ci.py
        python3 -m doctest ci.py
        touch $out
      '';
    };
}
