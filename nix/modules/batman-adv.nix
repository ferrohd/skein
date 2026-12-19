# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The pinned batman-adv (04 §5, 07 §5.2, ADR-082) where `skein.batman.enable` is set: on Skein nodes
# by `skein.enable`, on simhost and in the VM tests by hand. Importing the module alone changes
# nothing (ADR-085). batctl everywhere it is enabled, and on systems that boot a kernel the
# out-of-tree module, built for the booted kernel and loaded at boot. It installs to updates/, which
# depmod searches first, so it shadows the stock in-tree module of the same name. Sim nodes are
# containers: they share simhost's module.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  skeinPkgs = import ../pkgs { inherit pkgs; };
in
{
  options.skein.batman.enable = lib.mkEnableOption "the pinned batman-adv module and batctl (04 §5)";

  config = lib.mkIf config.skein.batman.enable (
    lib.mkMerge [
      {
        # batctl JSON is read by the sim metrics scraper (S2.11) and used on nodes for diagnostics.
        environment.systemPackages = [ skeinPkgs.batctl ];
      }
      (lib.mkIf (!config.boot.isContainer) {
        boot.extraModulePackages = [ (skeinPkgs.batmanAdvFor config.boot.kernelPackages) ];
        # Loaded by systemd-modules-load, so a broken module is a failed unit at boot. The fast-repair
        # patch (S5) adds `options batman_adv fast_repair=1` here (04 §6.4).
        boot.kernelModules = [ "batman_adv" ];
      })
    ]
  );
}
