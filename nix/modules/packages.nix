# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's package scope as the module argument `skeinPkgs` (ADR-221 item 1): built once per configuration from its own
# nixpkgs, crates included (ADR-099), and the source of every Skein package a module uses, each through an option
# that defaults to it (ADR-085 item 7). A function of `rustInputs`, the flake inputs the crates need, applied by the
# flake with `lib.modules.importApply`; the flake exports every NixOS module together with it. Its key keeps one
# instance wherever several modules bring it.
{ rustInputs }:
{ pkgs, ... }:
{
  _class = "nixos";
  key = "skein/packages";
  _module.args.skeinPkgs = import ../pkgs { inherit pkgs rustInputs; };
}
