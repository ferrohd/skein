# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The module arguments the other flake modules use. Top level: `skeinRustInputs`, the flake inputs the
# Rust build needs (crane, rust-overlay's `mkRustBin`; ADR-099). Per system: `pkgs`, `skeinPkgs`,
# Skein's package scope (nix/pkgs, ADR-085), and `rust`, its crane build of the workspace (nix/rust.nix,
# 07 §3).
{ inputs, ... }:
let
  skeinRustInputs = {
    inherit (inputs) crane;
    inherit (inputs.rust-overlay.lib) mkRustBin;
  };
in
{
  _module.args = { inherit skeinRustInputs; };

  perSystem =
    { system, ... }:
    let
      # nixpkgs as it is: the Rust toolchain comes from mkRustBin, not from an overlay.
      pkgs = inputs.nixpkgs.legacyPackages.${system};
      skeinPkgs = import ../pkgs {
        inherit pkgs;
        rustInputs = skeinRustInputs;
      };
    in
    {
      _module.args = {
        inherit pkgs skeinPkgs;
        inherit (skeinPkgs) rust;
      };
    };
}
