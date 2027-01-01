# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# A minimal NixOS system that boots a kernel (not a container), on the flake's nixpkgs: the eval tests' base for a
# system that is no sim node, so a kernel module or a platform module shows. A function of `flakeNixpkgs`
# (nix/flake/per-system.nix).
flakeNixpkgs: {
  imports = [ flakeNixpkgs ];
  nixpkgs.hostPlatform = "x86_64-linux";
  boot.loader.grub.enable = false;
  fileSystems."/" = {
    device = "none";
    fsType = "tmpfs";
  };
  system.stateVersion = "26.11";
}
