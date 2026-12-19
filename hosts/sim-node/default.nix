# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Simulator node: a systemd-nspawn container inside simhost (08 §2); the platform module
# (nix/modules/skein/platform/sim.nix) makes it a container.
{
  skein = {
    enable = true;
    platform = "sim";
  };
  nixpkgs.hostPlatform = "x86_64-linux";
  networking.hostName = "skein-sim";
  system.stateVersion = "26.11";
}
