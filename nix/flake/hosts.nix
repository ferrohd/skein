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
{
  flake = {
    nixosModules = {
      # With the flake inputs the crates need, so the module builds them from the configuration's own
      # nixpkgs (ADR-099).
      skein = lib.modules.importApply ../modules/skein { rustInputs = skeinRustInputs; };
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
          # skein-sim and the system its node containers boot (ADR-098): the module cannot build
          # either, so the flake passes them. The flake's revision is each run's provenance
          # (ADR-135), which `nixos-version --json` gives skein-sim; a dirty tree's ends in `-dirty`.
          (
            { config, ... }:
            {
              skein.simhost = {
                package = self.packages.${config.nixpkgs.hostPlatform.system}.skein-sim;
                nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
              };
              system.configurationRevision = self.rev or self.dirtyRev or null;
            }
          )
        ];
      };
    };
  };
}
