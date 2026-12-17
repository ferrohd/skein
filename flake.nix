# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
{
  description = "Skein — open-source MANET radio (802.11s + batman-adv, NixOS, Rust)";

  inputs = {
    # 07 §3: NixOS 26.11 ("Zokor"), pinned by flake.lock.
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
    crane.url = "github:ipetkov/crane";
    treefmt-nix = {
      url = "github:numtide/treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    git-hooks = {
      url = "github:cachix/git-hooks.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { self, nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = forAllSystems (pkgs: {
        # 07 §2. Rust comes from the pinned nixpkgs (stable, edition 2024 capable).
        default = pkgs.mkShell {
          packages = with pkgs; [
            # Rust
            cargo
            rustc
            clippy
            rustfmt
            rust-analyzer
            cargo-nextest
            cargo-deny
            cargo-machete
            protobuf
            pkg-config
            # Formatting and licensing
            treefmt
            nixfmt
            taplo
            reuse
            # Networking and media tools
            batctl
            iw
            gst_all_1.gstreamer
            # Nix tooling
            nixos-rebuild
            # Repository tooling (tools/gh-backlog)
            gh
            python3
          ];
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        };
      });

      checks = forAllSystems (pkgs: {
        devshell = self.devShells.${pkgs.stdenv.hostPlatform.system}.default;
      });
    };
}
