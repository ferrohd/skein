# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The pinned batman-adv (04 §5, 07 §5.2, ADR-082): batctl on every system, and on systems that boot a
# kernel (Skein nodes, simhost, VM tests) the out-of-tree module, built for the booted kernel and
# loaded at boot. It installs to updates/, which depmod searches first, so it shadows the stock
# in-tree module of the same name. Sim nodes are containers: they share simhost's module.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  config = lib.mkMerge [
    {
      # batctl JSON is read by the sim metrics scraper (S2.11) and used on nodes for diagnostics.
      environment.systemPackages = [ (pkgs.callPackage ../pkgs/batman-adv/batctl.nix { }) ];
    }
    (lib.mkIf (!config.boot.isContainer) {
      boot.extraModulePackages = [ (config.boot.kernelPackages.callPackage ../pkgs/batman-adv { }) ];
      # Loaded by systemd-modules-load, so a broken module is a failed unit at boot. The fast-repair
      # patch (S5) adds `options batman_adv fast_repair=1` here (04 §6.4).
      boot.kernelModules = [ "batman_adv" ];
    })
  ];
}
