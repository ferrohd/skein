# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# `nix flake check` (07 §3, 08 §4): the Rust checks, package builds, kernel configuration, C header
# numbers against the pinned headers, VM and eval tests, Markdown links and REUSE. `checks.treefmt`
# comes from nix/flake/formatting.nix, `checks.ci-tool` from nix/flake/ci.nix.
{
  self,
  inputs,
  lib,
  referenceNode,
  flakeNixpkgs,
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
      system,
      ...
    }:
    {
      checks =
        rust.checks
        // lib.getAttrs packageChecks skeinPkgs
        // {
          devshell = config.devShells.default;
          wpa-supplicant-patches = pkgs.callPackage ../pkgs/wpa-supplicant/provenance.nix { };
          kernel-config = skeinPkgs.linuxSkein.check;
          header-numbers = import ../tests/header-numbers.nix {
            inherit pkgs;
            inherit (skeinPkgs)
              linux-skein
              mac80211-hwsim
              batman-adv
              wmediumd
              ;
          };
          vm-smoke = import ../tests/vm/smoke.nix {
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
          # The rule of checks.test-util-dev-only and the binaries' closures on seeded manifests (ADR-176),
          # checks.core-purity's (ADR-175) and checks.test-code-placement's (ADR-176) on seeded
          # sources, checks.passphrase-binaries' on seeded manifests (ADR-190, ADR-198).
          eval-crates = import ../tests/eval-crates.nix {
            inherit pkgs;
            inherit (pkgs) lib;
          };
        }
        # VM tests need KVM; the eval tests read the x86_64 reference node.
        // lib.optionalAttrs (system == "x86_64-linux") {
          vm-kernel = import ../tests/vm/kernel.nix {
            inherit pkgs;
            inherit (skeinPkgs) linuxSkein;
            kernelModule = self.nixosModules.linux-skein;
          };
          vm-batman = import ../tests/vm/batman.nix {
            inherit pkgs;
            modules = [
              self.nixosModules.linux-skein
              self.nixosModules.batman-adv
            ];
          };
          vm-wpa-supplicant = import ../tests/vm/wpa-supplicant.nix {
            inherit pkgs;
            kernelModule = self.nixosModules.linux-skein;
            wpaSupplicant = skeinPkgs.wpa-supplicant;
          };
          vm-wmediumd = import ../tests/vm/wmediumd.nix {
            inherit pkgs;
            inherit (skeinPkgs) wmediumd;
            wpaSupplicant = skeinPkgs.wpa-supplicant;
            modules = [
              self.nixosModules.linux-skein
              self.nixosModules.mac80211-hwsim
            ];
          };
          vm-simhost = import ../tests/vm/simhost.nix {
            inherit pkgs;
            inherit (skeinPkgs) linuxSkein;
            simhostModule = self.nixosModules.simhost;
          };
          vm-sim-testbed = import ../tests/vm/sim-testbed.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-mesh-3 = import ../tests/vm/mesh-3.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-links = import ../tests/vm/sim-links.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-airtime = import ../tests/vm/sim-airtime.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-multicast = import ../tests/vm/sim-multicast.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-events = import ../tests/vm/sim-events.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-power = import ../tests/vm/sim-power.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-routes = import ../tests/vm/sim-routes.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-tls = import ../tests/vm/sim-tls.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          vm-sim-traffic = import ../tests/vm/sim-traffic.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simhostModule = self.nixosModules.simhost;
            nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
          };
          # The scenario library (S2.14a, ADR-187): no VM, the link budget alone.
          sim-scenarios = import ../tests/sim-scenarios.nix {
            inherit pkgs;
            skeinSim = skeinPkgs.rust.packages.skein-sim;
            simNode = self.nixosConfigurations.sim-node;
          };
          # ADR-099: a node builds the crates from its own nixpkgs, which here is the flake's, so its
          # binaries are the very derivations CI builds and caches.
          node-rust-packages = import ../tests/node-rust-packages.nix {
            inherit pkgs;
            node = self.nixosConfigurations.sim-node.config.skein.staticMesh.package;
            flake = skeinPkgs.rust.packages.skein-static-mesh;
          };
          eval-disabled = import ../tests/eval-disabled.nix {
            inherit pkgs flakeNixpkgs;
            inherit (inputs.nixpkgs.lib) nixosSystem;
            skeinModule = self.nixosModules.skein;
          };
          eval-defaults = import ../tests/eval-defaults.nix {
            inherit pkgs;
            nixosConfiguration = referenceNode;
          };
          eval-profiles = import ../tests/eval-profiles.nix {
            inherit pkgs;
            nixosConfiguration = referenceNode;
          };
          eval-options = import ../tests/eval-options.nix {
            inherit pkgs;
            inherit (pkgs) lib;
            nixosConfiguration = referenceNode;
          };
          eval-pending = import ../tests/eval-pending.nix {
            inherit pkgs referenceNode;
            inherit (pkgs) lib;
            hosts = self.nixosConfigurations;
          };
          eval-platforms = import ../tests/eval-platforms.nix {
            inherit pkgs referenceNode flakeNixpkgs;
            inherit (pkgs) lib;
            inherit (inputs.nixpkgs.lib) nixosSystem;
            skeinModule = self.nixosModules.skein;
            simNode = self.nixosConfigurations.sim-node;
          };
          sim-node-closure = import ../tests/sim-node-closure.nix {
            inherit pkgs;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          eval-profiles-readonly = import ../tests/eval-profiles-readonly.nix {
            inherit pkgs;
            inherit (pkgs) lib;
            nixosConfiguration = referenceNode;
          };
          profile-data-sealed = import ../tests/profile-data-sealed.nix {
            inherit pkgs;
            inherit (pkgs) lib;
          };
          regulatory-checks = import ../tests/regulatory {
            inherit pkgs;
            inherit (pkgs) lib;
            nixosConfiguration = referenceNode;
          };
          rust-fixtures =
            let
              fixtures = import ../fixtures.nix {
                inherit pkgs;
                nixosConfiguration = referenceNode;
              };
            in
            import ../tests/rust-fixtures.nix {
              inherit pkgs fixtures;
              # The committed fixtures alone, so the check re-runs when one of them or what generates it changes, not
              # on every commit.
              src = lib.fileset.toSource {
                root = ../..;
                fileset = lib.fileset.unions (map (f: ../.. + "/${f.path}") fixtures);
              };
            };
          regdb-dfs = import ../tests/regdb-dfs.nix {
            inherit pkgs;
            inherit (pkgs) lib;
          };
        };
    };
}
