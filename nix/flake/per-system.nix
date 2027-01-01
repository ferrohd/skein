# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The module arguments the other flake modules use. Top level: `skeinRustInputs`, the flake inputs the
# Rust build needs (crane, rust-overlay's `mkRustBin`; ADR-099), and `flakeNixpkgs`, a NixOS module
# that gives a configuration the flake's nixpkgs. Per system: `pkgs`, `skeinPkgs`, Skein's package
# scope (nix/pkgs, ADR-085), and `rust`, its crane build of the workspace (nix/pkgs/rust, 07 §3).
{ inputs, ... }:
let
  skeinRustInputs = {
    inherit (inputs) crane;
    inherit (inputs.rust-overlay.lib) mkRustBin;
  };
  # The flake's nixpkgs for a configuration evaluated natively on its host platform (the reference
  # node, the hosts, the eval tests' own systems). Without it, each `nixosSystem` and each
  # `extendModules` of the eval tests instantiates nixpkgs again: regulatory-checks evaluated in
  # 21.9 s instead of 9.9 s (local, 2026-12-26). A host's `nixpkgs.overlays` would instantiate it
  # again, and its `nixpkgs.config` fails evaluation. ADR-099 holds: the node builds the crates from
  # its own nixpkgs, which is the flake's. Not for a cross-compiled host (a later evk-* or
  # carrier-reva): NixOS ignores `nixpkgs.buildPlatform` once `nixpkgs.pkgs` is set, so such a host
  # keeps its own instance.
  flakeNixpkgs =
    { config, ... }:
    {
      nixpkgs.pkgs = inputs.nixpkgs.legacyPackages.${config.nixpkgs.hostPlatform.system};
    };
in
{
  _module.args = { inherit skeinRustInputs flakeNixpkgs; };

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
