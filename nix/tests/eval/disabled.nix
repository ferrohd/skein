# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.17, ADR-085 item 7): importing nixosModules.skein changes nothing until it is
# enabled. A system that imports it with `skein.enable = false` has the same toplevel derivation
# as the same system without it: same kernel, same kernel modules, same everything. Pure
# evaluation; nothing is built.
{
  pkgs,
  nixosSystem,
  skeinModule,
  flakeNixpkgs,
}:
let
  # A minimal system that boots a kernel (not a container), so the kernel modules would show.
  base = {
    imports = [ flakeNixpkgs ];
    nixpkgs.hostPlatform = "x86_64-linux";
    boot.loader.grub.enable = false;
    fileSystems."/" = {
      device = "none";
      fsType = "tmpfs";
    };
    system.stateVersion = "26.11";
  };
  toplevel =
    modules:
    builtins.unsafeDiscardStringContext
      (nixosSystem { inherit modules; }).config.system.build.toplevel.drvPath;
in
pkgs.runCommand "eval-disabled"
  {
    without = toplevel [ base ];
    disabled = toplevel [
      base
      skeinModule
      { skein.enable = false; }
    ];
  }
  ''
    if [ "$without" != "$disabled" ]; then
      echo "importing nixosModules.skein with skein.enable = false changes the system:" >&2
      echo "  without the module: $without" >&2
      echo "  module, disabled:   $disabled" >&2
      exit 1
    fi
    echo "nixosModules.skein with skein.enable = false: same toplevel as without it ($without)"
    touch $out
  ''
