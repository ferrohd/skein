# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The pinned batman-adv (04 §5, 07 §5.2, ADR-082) where `skein.batman.enable` is set: on Skein nodes
# by `skein.enable`, on simhost and in the VM tests by hand. Importing the module alone changes
# nothing (ADR-085). batctl everywhere it is enabled, and on systems that boot a kernel the
# out-of-tree module, built for the booted kernel and loaded at boot. It installs to updates/, which
# depmod searches first, so it shadows the stock in-tree module of the same name. Sim nodes are
# containers: they share simhost's module. Packages come from Skein's package scope (`skeinPkgs`,
# nix/modules/packages.nix).
{
  config,
  lib,
  skeinPkgs,
  ...
}:
let
  cfg = config.skein.batman;
in
{
  options.skein.batman = {
    enable = lib.mkEnableOption "the pinned batman-adv module and batctl (04 §5)";
    # The fast-repair patch (S5.03) reaches the module here (ADR-085 item 7, ADR-221 item 1).
    modulePackage = lib.mkOption {
      type = lib.types.package;
      default = skeinPkgs.batmanAdvFor config.boot.kernelPackages;
      defaultText = lib.literalExpression "skeinPkgs.batmanAdvFor config.boot.kernelPackages";
      description = "The pinned out-of-tree batman-adv module (07 §5.2), built for the booted kernel.";
    };
    batctlPackage = lib.mkPackageOption skeinPkgs "batctl" { pkgsText = "skeinPkgs"; };
  };

  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      {
        # batctl JSON is read by the sim metrics scraper (S2.11) and used on nodes for diagnostics.
        environment.systemPackages = [ cfg.batctlPackage ];
      }
      (lib.mkIf (!config.boot.isContainer) {
        boot.extraModulePackages = [ cfg.modulePackage ];
        # Loaded by systemd-modules-load, so a broken module is a failed unit at boot. The fast-repair
        # patch (S5) adds `options batman_adv fast_repair=1` here (04 §6.4).
        boot.kernelModules = [ "batman_adv" ];
      })
    ]
  );
}
