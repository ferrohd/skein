# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.17, ADR-085 item 7), a nix-unit suite (ADR-221 item 4): importing nixosModules.skein changes nothing
# until it is enabled. A system that imports it with `skein.enable = false` has the same toplevel derivation as the
# same system without it: same kernel, same kernel modules, same everything. Pure evaluation; nothing is built.
{
  lib,
  nixosSystem,
  skeinModule,
  flakeNixpkgs,
}:
let
  # A system that boots a kernel (not a container), so the kernel modules would show.
  base = import ./lib/base.nix flakeNixpkgs;
  toplevel =
    modules:
    builtins.unsafeDiscardStringContext
      (nixosSystem { inherit modules; }).config.system.build.toplevel.drvPath;
in
import ./lib/suite.nix { inherit lib; } [
  {
    name = "nixosModules.skein with skein.enable = false leaves the system as it is";
    expr = toplevel [
      base
      skeinModule
      { skein.enable = false; }
    ];
    expected = toplevel [ base ];
  }
]
