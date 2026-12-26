# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The dev shell (07 §2) and its pre-commit hooks (treefmt, clippy, reuse lint) through git-hooks.nix's
# flake module. The hooks add no flake check: CI runs the same tools as separate checks, and the
# clippy hook fetches crates. `devShells.advisories`: CI's cargo-deny advisories, without the rest.
{ inputs, ... }:
{
  imports = [ inputs.git-hooks.flakeModule ];

  perSystem =
    {
      config,
      pkgs,
      rust,
      ...
    }:
    {
      pre-commit = {
        check.enable = false;
        settings.hooks = {
          # Runs the treefmt-nix wrapper of nix/flake/formatting.nix (wired by the flake module).
          treefmt.enable = true;
          clippy = {
            enable = true;
            # The hook may run outside the dev shell: its cargo brings the linker (rust-overlay's rustc,
            # unlike nixpkgs' one, uses the `cc` on PATH) and protoc (skein-proto's build script).
            packageOverrides = {
              cargo = pkgs.symlinkJoin {
                name = "cargo-for-hooks";
                paths = [
                  rust.toolchain
                  pkgs.stdenv.cc
                  pkgs.protobuf
                ];
              };
              clippy = rust.toolchain;
            };
            # Warnings denied as AGENTS.md's lint command denies them, by Cargo's `build.warnings`, so the two
            # share clippy's results: `-D warnings` reaches clippy-driver in CLIPPY_ARGS, which it records as an
            # input of each workspace crate, and each switch between hook and command re-checked them all.
            settings = {
              denyWarnings = false;
              offline = false;
              extraArgs = "--config 'build.warnings=\"deny\"' --workspace --all-targets";
            };
            files = "\\.rs$|Cargo\\.(toml|lock)$";
          };
          reuse.enable = true;
        };
      };

      # 07 §2. Rust (cargo, rustc, clippy, rustfmt, rust-analyzer, rust-src) comes from rust-toolchain.toml
      # (ADR-074); everything else from the pinned nixpkgs.
      devShells.default = pkgs.mkShell {
        packages =
          with pkgs;
          [
            # Rust
            rust.toolchain
            rust.rustdocCodes
            cargo-nextest
            cargo-deny
            cargo-insta
            protobuf
            pkg-config
            # Formatting and licensing (treefmt with the repository configuration)
            config.treefmt.build.wrapper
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
          ]
          ++ config.pre-commit.settings.enabledPackages;
        inherit (config.pre-commit) shellHook;
      };

      # CI's advisories job (ci.yml): cargo-deny and what it runs, without the default shell's tools and
      # hooks. `cargo metadata` asks rustc for its version and target; the advisory database comes by git's
      # CLI. cargo and rustc are the toolchain's own components (ADR-074's release) without its aggregate,
      # which adds clippy, rustfmt, rust-analyzer, rust-src and a C compiler: 0.62 GiB in 67 paths against
      # the default shell's 1.96 GiB in 204 (2026-12-26).
      devShells.advisories = pkgs.mkShellNoCC {
        packages = [
          pkgs.cargo-deny
          pkgs.gitMinimal
        ]
        ++ (with rust.toolchain.availableComponents; [
          cargo
          rustc
        ]);
      };
    };
}
