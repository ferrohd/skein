# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# NixOS modules and hosts (07 §3). Each host sets its own `nixpkgs.hostPlatform` (ADR-085), and
# `flakeNixpkgs` gives it the flake's nixpkgs for that platform.
{
  self,
  inputs,
  lib,
  skeinRustInputs,
  flakeNixpkgs,
  ...
}:
let
  packages = lib.modules.importApply ../modules/packages.nix { rustInputs = skeinRustInputs; };
  # `_class`: imported into another module system (a flake-parts module, home-manager), a module
  # fails with the class it expects instead of a misleading option error (ADR-221).
  withPackages = module: {
    _class = "nixos";
    _file = module;
    imports = [
      module
      packages
    ];
  };
in
{
  flake = {
    # Each with Skein's package scope, built from the configuration's own nixpkgs with the flake inputs the
    # crates need (ADR-099, ADR-221 item 1): one instance per configuration, whichever of them it imports.
    nixosModules = lib.mapAttrs (_: withPackages) {
      skein = ../modules/skein;
      # The kernel alone, for systems that are not Skein nodes (simhost, VM tests).
      linux-skein = ../modules/linux-skein.nix;
      # The pinned batman-adv module and batctl, for systems that are not Skein nodes (simhost, VM tests).
      batman-adv = ../modules/batman-adv.nix;
      # The simulator's patched mac80211_hwsim (ADR-088), for simhost and the VM tests of its medium.
      mac80211-hwsim = ../modules/mac80211-hwsim.nix;
      # The machine the simulator runs on (ADR-090), for the simhost host and the VM tests.
      simhost = ../modules/simhost.nix;
    };

    nixosConfigurations = {
      sim-node = inputs.nixpkgs.lib.nixosSystem {
        modules = [
          self.nixosModules.skein
          ../../hosts/sim-node
          flakeNixpkgs
        ];
      };
      simhost = inputs.nixpkgs.lib.nixosSystem {
        modules = [
          self.nixosModules.simhost
          ../../hosts/simhost
          flakeNixpkgs
          # The system its node containers boot (ADR-098), which the module cannot build, so the
          # flake passes it. The flake's revision is each run's provenance (ADR-135), which
          # `nixos-version --json` gives skein-sim; a dirty tree's ends in `-dirty`.
          {
            skein.simhost.nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
            system.configurationRevision = self.rev or self.dirtyRev or null;
          }
        ];
      };
    };
  };
}
