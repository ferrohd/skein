# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Boots linux-skein (07 §5.1, ADR-082) where `skein.kernel.enable` is set: on Skein nodes by
# `skein.enable`, on simhost and in the VM tests by hand. Importing the module alone changes nothing
# (ADR-085). Containers (sim nodes) share their host's kernel. A platform module may override it.
#
# linux-skein comes with Skein's cfg80211 (ADR-109), built for the booted kernel: the stock module
# with a patch that shares DFS state only among the wiphys of one network namespace, one that
# accepts a mesh point's IGTKs, which Linux refuses since 7.3 (ADR-131), and one that acts on a released
# netlink socket only in its own network namespace (ADR-160). It installs to updates/, which
# depmod searches first, so it shadows the in-tree module; the radio drivers and mac80211 load it as
# their dependency. Packages come from Skein's package scope (`skeinPkgs`, nix/modules/packages.nix).
{
  config,
  lib,
  skeinPkgs,
  ...
}:
let
  cfg = config.skein.kernel;
in
{
  options.skein.kernel = {
    enable = lib.mkEnableOption "linux-skein (07 §5.1) as the booted kernel";
    cfg80211Package = lib.mkOption {
      type = lib.types.package;
      default = skeinPkgs.cfg80211For config.boot.kernelPackages;
      defaultText = lib.literalExpression "skeinPkgs.cfg80211For config.boot.kernelPackages";
      description = "Skein's cfg80211 (ADR-109, ADR-131, ADR-160), built for the booted kernel.";
    };
  };

  config = lib.mkIf (cfg.enable && !config.boot.isContainer) {
    boot.kernelPackages = lib.mkDefault skeinPkgs.linuxSkein.packages;
    boot.extraModulePackages = [ cfg.cfg80211Package ];
  };
}
