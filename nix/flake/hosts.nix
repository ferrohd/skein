# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# NixOS modules and hosts (07 §3). Each host sets its own `nixpkgs.hostPlatform` (ADR-085).
{ self, inputs, ... }:
{
  flake = {
    nixosModules = {
      skein = ../modules/skein;
      # The kernel alone, for systems that are not Skein nodes (simhost, VM tests).
      linux-skein = ../modules/linux-skein.nix;
      # The pinned batman-adv module and batctl, for systems that are not Skein nodes (simhost, VM tests).
      batman-adv = ../modules/batman-adv.nix;
      # The simulator's patched mac80211_hwsim (ADR-088), for simhost and the VM tests of its medium.
      mac80211-hwsim = ../modules/mac80211-hwsim.nix;
    };

    nixosConfigurations.sim-node = inputs.nixpkgs.lib.nixosSystem {
      modules = [
        self.nixosModules.skein
        ../../hosts/sim-node
      ];
    };
  };
}
