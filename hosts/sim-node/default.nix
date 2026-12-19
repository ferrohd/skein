# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Simulator node: a systemd-nspawn container inside simhost (08 §2). The lean platform profile
# (nix/modules/skein/platform/sim.nix) arrives with S1.12.
{
  skein = {
    enable = true;
    platform = "sim";
  };
  nixpkgs.hostPlatform = "x86_64-linux";
  boot.isContainer = true;
  networking.hostName = "skein-sim";
  system.stateVersion = "26.11";
}
