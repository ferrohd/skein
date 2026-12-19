# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# `nix flake check` (07 §3, 08 §4): the Rust checks, package builds, kernel configuration, VM and
# eval tests, Markdown links and REUSE. `checks.treefmt` comes from nix/flake/formatting.nix.
{ self, lib, ... }:
{
  perSystem =
    {
      config,
      pkgs,
      rust,
      system,
      ...
    }:
    {
      checks =
        rust.checks
        // {
          devshell = config.devShells.default;
          inherit (config.packages) batman-adv batctl wpa-supplicant;
          wpa-supplicant-patches = pkgs.callPackage ../pkgs/wpa-supplicant/provenance.nix { };
          kernel-config =
            (import ../pkgs/linux-skein {
              inherit pkgs;
              inherit (pkgs) lib;
            }).check;
          vm-smoke = import ../tests/smoke.nix {
            inherit pkgs;
            kernelModule = self.nixosModules.linux-skein;
          };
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
        }
        # VM tests need KVM; the eval tests read the x86_64 sim-node.
        // lib.optionalAttrs (system == "x86_64-linux") {
          vm-kernel = import ../tests/kernel.nix {
            inherit pkgs;
            kernelModule = self.nixosModules.linux-skein;
          };
          vm-batman = import ../tests/batman.nix {
            inherit pkgs;
            modules = [
              self.nixosModules.linux-skein
              self.nixosModules.batman-adv
            ];
          };
          vm-wpa-supplicant = import ../tests/wpa-supplicant.nix {
            inherit pkgs;
            kernelModule = self.nixosModules.linux-skein;
            wpaSupplicant = config.packages.wpa-supplicant;
          };
          eval-sim-node = import ../tests/eval-sim-node.nix {
            inherit pkgs;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          eval-profiles = import ../tests/eval-profiles.nix {
            inherit pkgs;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          regulatory-checks = import ../tests/regulatory {
            inherit pkgs;
            inherit (pkgs) lib;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          rust-fixtures = import ../tests/rust-fixtures.nix {
            inherit pkgs;
            src = self;
            fixtures = import ../fixtures.nix {
              inherit pkgs;
              nixosConfiguration = self.nixosConfigurations.sim-node;
            };
          };
          regdb-dfs = import ../tests/regdb-dfs.nix {
            inherit pkgs;
            inherit (pkgs) lib;
          };
        };
    };
}
