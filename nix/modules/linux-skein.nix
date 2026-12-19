# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Boots linux-skein (07 §5.1, ADR-082) on every system that boots a kernel: Skein nodes, simhost and
# the VM tests. Containers (sim nodes) share their host's kernel. A platform module may override it.
{
  config,
  lib,
  pkgs,
  ...
}:
{
  config = lib.mkIf (!config.boot.isContainer) {
    boot.kernelPackages = lib.mkDefault (import ../pkgs/linux-skein { inherit lib pkgs; }).packages;
  };
}
