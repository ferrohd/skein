# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# `callTest` (ADR-221 item 5), the per-system module argument the checks, the experiments and the reports call their
# files with: `lib.callPackageWith` over `pkgs`, `lib` and the values below, so a test file names what it takes and
# gets `.override` for its other arguments. Not over all of nixpkgs: an argument with a default whose name is a
# package's (`check`, sim-reboot's) would silently get that package.
{
  self,
  inputs,
  referenceNode,
  flakeNixpkgs,
  ...
}:
{
  perSystem =
    { pkgs, skeinPkgs, ... }:
    {
      _module.args.callTest = pkgs.lib.callPackageWith {
        inherit
          pkgs
          skeinPkgs
          referenceNode
          flakeNixpkgs
          ;
        inherit (pkgs) lib;
        inherit (skeinPkgs)
          linuxSkein
          linux-skein
          batman-adv
          mac80211-hwsim
          wmediumd
          ;
        wpaSupplicant = skeinPkgs.wpa-supplicant;
        skeinSim = skeinPkgs.rust.packages.skein-sim;
        # Most eval tests read the reference node (ADR-085 item 8).
        nixosConfiguration = referenceNode;
        inherit (inputs.nixpkgs.lib) nixosSystem;
        skeinModule = self.nixosModules.skein;
        kernelModule = self.nixosModules.linux-skein;
        batmanModule = self.nixosModules.batman-adv;
        hwsimModule = self.nixosModules.mac80211-hwsim;
        simhostModule = self.nixosModules.simhost;
        # The simulator's VM tests' shared module, a function of the node system.
        simTest = import ../tests/vm/lib/sim.nix { simhostModule = self.nixosModules.simhost; };
        # Scenarios as Nix values (ADR-221 item 5).
        scenarioLib = import ../tests/vm/lib/scenarios.nix { inherit pkgs; };
        hosts = self.nixosConfigurations;
        simNode = self.nixosConfigurations.sim-node;
        nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
      };
    };
}
