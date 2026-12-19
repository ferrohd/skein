# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Boots linux-skein (07 §5.1, ADR-082) where `skein.kernel.enable` is set: on Skein nodes by
# `skein.enable`, on simhost and in the VM tests by hand. Importing the module alone changes nothing
# (ADR-085). Containers (sim nodes) share their host's kernel. A platform module may override it.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  options.skein.kernel.enable = lib.mkEnableOption "linux-skein (07 §5.1) as the booted kernel";

  config = lib.mkIf (config.skein.kernel.enable && !config.boot.isContainer) {
    boot.kernelPackages = lib.mkDefault (import ../pkgs { inherit pkgs; }).linuxSkein.packages;
  };
}
