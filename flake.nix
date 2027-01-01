# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
{
  description = "Skein — open-source MANET radio (802.11s + batman-adv, NixOS, Rust)";

  # Public binary cache filled by CI (S0.09). Nix asks once whether to trust these settings.
  nixConfig = {
    extra-substituters = [ "https://skein.cachix.org" ];
    extra-trusted-public-keys = [
      "skein.cachix.org-1:HQp3iKeVXGO29RJKOtXV0Mf3iVCE+oGTpHkR/2K/Zr0="
    ];
  };

  inputs = {
    # 07 §3: NixOS 26.11 ("Zokor"), pinned by flake.lock.
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
    flake-parts = {
      url = "github:hercules-ci/flake-parts";
      inputs.nixpkgs-lib.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
    # ADR-074: latest stable Rust from rust-toolchain.toml; flake.lock pins the release.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    treefmt-nix = {
      url = "github:numtide/treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    git-hooks = {
      url = "github:cachix/git-hooks.nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # ADR-221 item 4: the eval tests as nix-unit suites, whose failing cases name their errors; its
    # flake-parts module runs them in `checks.nix-unit`, with nixpkgs' nix-unit.
    nix-unit = {
      url = "github:nix-community/nix-unit";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.treefmt-nix.follows = "treefmt-nix";
      inputs.nix-github-actions.follows = "";
    };
  };

  # ADR-085: each output group is a flake-parts module in nix/flake/.
  outputs =
    inputs@{ flake-parts, ... }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      imports = [
        ./nix/flake/per-system.nix
        ./nix/flake/formatting.nix
        ./nix/flake/devshell.nix
        ./nix/flake/packages.nix
        ./nix/flake/reference-node.nix
        ./nix/flake/tests.nix
        ./nix/flake/checks.nix
        ./nix/flake/nix-unit.nix
        ./nix/flake/experiments.nix
        ./nix/flake/reports.nix
        ./nix/flake/apps.nix
        ./nix/flake/hosts.nix
        ./nix/flake/ci.nix
      ];
    };
}
