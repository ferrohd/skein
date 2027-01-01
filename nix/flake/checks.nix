# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# `nix flake check` (07 §3, 08 §4): the Rust checks, package builds, kernel configuration, C header
# numbers against the pinned headers, VM and eval tests, Markdown links and REUSE. `checks.treefmt`
# comes from nix/flake/formatting.nix, `checks.ci-tool` from nix/flake/ci.nix.
{
  self,
  lib,
  ...
}:
let
  # Packages that are checks too, so that `nix flake check` builds them. CI builds them as packages
  # and leaves them out of the checks by this list (ci.nix).
  packageChecks = [
    "batman-adv"
    "batctl"
    "cfg80211"
    "wpa-supplicant"
    "wmediumd"
    "mac80211-hwsim"
  ];
in
{
  _module.args = { inherit packageChecks; };

  perSystem =
    {
      config,
      pkgs,
      rust,
      skeinPkgs,
      callTest,
      system,
      ...
    }:
    let
      # The simulator's VM tests (08 §4, ADR-090): each takes skein-sim, simhost's module and the
      # sim-node system through `callTest`.
      simTests = [
        "mesh-3"
        "sim-testbed"
        "sim-links"
        "sim-airtime"
        "sim-multicast"
        "sim-events"
        "sim-power"
        "sim-routes"
        "sim-tls"
        "sim-traffic"
      ];
    in
    {
      checks =
        rust.checks
        // lib.getAttrs packageChecks skeinPkgs
        // {
          devshell = config.devShells.default;
          wpa-supplicant-patches = pkgs.callPackage ../pkgs/wpa-supplicant/provenance.nix { };
          kernel-config = skeinPkgs.linuxSkein.check;
          header-numbers = callTest ../checks/header-numbers.nix { };
          vm-smoke = callTest ../tests/vm/smoke.nix { };
          # Internal links and anchors in all Markdown files (S0.11); external links are not fetched.
          docs-links = pkgs.runCommand "docs-links" { nativeBuildInputs = [ pkgs.lychee ]; } ''
            export HOME=$TMPDIR SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt
            cd ${self}
            lychee --offline --include-fragments --no-progress '**/*.md'
            touch $out
          '';
          reuse = pkgs.runCommand "reuse-lint" { nativeBuildInputs = [ pkgs.reuse ]; } ''
            cd ${self}
            reuse lint
            touch $out
          '';
          # The rules of checks.test-util-dev-only and checks.passphrase-binaries, and the binaries'
          # closures, on seeded manifests (ADR-176, ADR-190, ADR-198).
          eval-crates = callTest ../tests/eval/crates.nix { };
        }
        # VM tests need KVM; the eval tests read the x86_64 reference node.
        // lib.optionalAttrs (system == "x86_64-linux") (
          lib.genAttrs' simTests (name: lib.nameValuePair "vm-${name}" (callTest ../tests/vm/${name}.nix { }))
          // {
            vm-kernel = callTest ../tests/vm/kernel.nix { };
            vm-batman = callTest ../tests/vm/batman.nix {
              modules = [
                self.nixosModules.linux-skein
                self.nixosModules.batman-adv
              ];
            };
            vm-wpa-supplicant = callTest ../tests/vm/wpa-supplicant.nix { };
            vm-wmediumd = callTest ../tests/vm/wmediumd.nix {
              modules = [
                self.nixosModules.linux-skein
                self.nixosModules.mac80211-hwsim
              ];
            };
            vm-simhost = callTest ../tests/vm/simhost.nix { };
            # The scenario library (S2.14a, ADR-187): no VM, the link budget alone.
            sim-scenarios = callTest ../checks/sim-scenarios.nix { };
            # ADR-099: a node builds the crates from its own nixpkgs, which here is the flake's, so its
            # binaries are the very derivations CI builds and caches.
            node-rust-packages = callTest ../checks/node-rust-packages.nix {
              pairs = {
                "sim-node's skein-static-mesh" = {
                  node = self.nixosConfigurations.sim-node.config.skein.staticMesh.package;
                  flake = skeinPkgs.rust.packages.skein-static-mesh;
                };
                "simhost's skein-sim" = {
                  node = self.nixosConfigurations.simhost.config.skein.simhost.package;
                  flake = skeinPkgs.rust.packages.skein-sim;
                };
              };
            };
            eval-disabled = callTest ../tests/eval/disabled.nix { };
            eval-defaults = callTest ../tests/eval/defaults.nix { };
            eval-profiles = callTest ../tests/eval/profiles.nix { };
            eval-options = callTest ../tests/eval/options.nix { };
            eval-pending = callTest ../tests/eval/pending.nix { };
            eval-platforms = callTest ../tests/eval/platforms.nix { };
            eval-profiles-readonly = callTest ../tests/eval/profiles-readonly.nix { };
            regulatory-checks = callTest ../tests/regulatory { };
            rust-fixtures =
              let
                fixtures = callTest ../checks/rust-fixtures/fixtures.nix { };
              in
              callTest ../checks/rust-fixtures {
                inherit fixtures;
                # The committed fixtures alone, so the check re-runs when one of them or what generates it changes, not
                # on every commit.
                src = lib.fileset.toSource {
                  root = ../..;
                  fileset = lib.fileset.unions (map (f: ../.. + "/${f.path}") fixtures);
                };
              };
            regdb-dfs = callTest ../checks/regdb-dfs.nix { };
          }
        );
    };
}
