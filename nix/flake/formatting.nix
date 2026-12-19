# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# `nix fmt` and `checks.treefmt` (07 §2): treefmt-nix's flake module with nix/treefmt.nix. rustfmt
# comes from the toolchain of rust-toolchain.toml (ADR-074).
{ inputs, ... }:
{
  imports = [ inputs.treefmt-nix.flakeModule ];

  perSystem =
    { rust, ... }:
    {
      treefmt = {
        imports = [ ../treefmt.nix ];
        programs.rustfmt.package = rust.toolchain;
      };
    };
}
