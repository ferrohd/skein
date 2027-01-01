# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# simhost (08 §2.1, ADR-090): the NixOS VM the simulator runs in. A VM only, so it imports NixOS's
# qemu-vm module; `config.system.build.vm` runs it. QEMU's default size until S2.15b and S2.15c set it.
{ modulesPath, ... }:
{
  imports = [ "${modulesPath}/virtualisation/qemu-vm.nix" ];

  skein.simhost.enable = true;
  nixpkgs.hostPlatform = "x86_64-linux";
  networking.hostName = "simhost";
  system.stateVersion = "26.11";
}
