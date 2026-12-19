# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The per-system module arguments the other flake modules use: `pkgs` with the Rust toolchain
# overlay, and `rust`, the crane build of the workspace (nix/rust.nix, 07 §3).
{ inputs, ... }:
{
  perSystem =
    { system, pkgs, ... }:
    {
      _module.args = {
        # The overlay only adds `rust-bin`; nixpkgs' own rustc (kernel, tools) is unchanged.
        pkgs = import inputs.nixpkgs {
          inherit system;
          overlays = [ inputs.rust-overlay.overlays.default ];
        };
        rust = import ../rust.nix {
          inherit pkgs;
          inherit (inputs) crane;
        };
      };
    };
}
