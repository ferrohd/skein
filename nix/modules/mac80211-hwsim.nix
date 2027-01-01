# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The simulator's patched mac80211_hwsim (08 §2.1, ADR-088) where `skein.hwsim.enable` is set: on
# simhost (S2.01) and in the VM tests of the simulator's medium. Never on Skein nodes: `skein.enable`
# does not set it. The module is built for the booted kernel and installs to updates/, which depmod
# searches first, so `modprobe mac80211_hwsim` loads it instead of the in-tree module. Sim nodes are
# containers: they share simhost's module. Packages come from Skein's package scope (`skeinPkgs`,
# nix/modules/packages.nix).
{
  config,
  lib,
  skeinPkgs,
  ...
}:
let
  cfg = config.skein.hwsim;
in
{
  options.skein.hwsim = {
    enable = lib.mkEnableOption "the simulator's patched mac80211_hwsim (ADR-088)";
    modulePackage = lib.mkOption {
      type = lib.types.package;
      default = skeinPkgs.hwsimFor config.boot.kernelPackages;
      defaultText = lib.literalExpression "skeinPkgs.hwsimFor config.boot.kernelPackages";
      description = "The simulator's patched mac80211_hwsim (ADR-088), built for the booted kernel.";
    };
  };

  config = lib.mkIf (cfg.enable && !config.boot.isContainer) {
    boot.extraModulePackages = [ cfg.modulePackage ];
  };
}
