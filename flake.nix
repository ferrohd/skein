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
  };

  outputs =
    {
      self,
      nixpkgs,
      crane,
      rust-overlay,
      treefmt-nix,
      git-hooks,
      ...
    }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          let
            # The overlay only adds `rust-bin`; nixpkgs' own rustc (kernel, tools) is unchanged.
            pkgs = import nixpkgs {
              inherit system;
              overlays = [ rust-overlay.overlays.default ];
            };
            rust = import ./nix/rust.nix { inherit pkgs crane; };
            treefmt = treefmt-nix.lib.evalModule pkgs {
              imports = [ ./nix/treefmt.nix ];
              programs.rustfmt.package = rust.toolchain;
            };
            # 07 §2: pre-commit hooks (treefmt, clippy, reuse lint). Installed by the dev shell;
            # CI runs the same tools as separate checks.
            pre-commit = git-hooks.lib.${system}.run {
              src = ./.;
              hooks = {
                treefmt = {
                  enable = true;
                  packageOverrides.treefmt = treefmt.config.build.wrapper;
                };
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
                  settings = {
                    denyWarnings = true;
                    offline = false;
                    extraArgs = "--workspace --all-targets";
                  };
                  files = "\\.rs$|Cargo\\.(toml|lock)$";
                };
                reuse.enable = true;
              };
            };
          in
          f {
            inherit
              system
              pkgs
              treefmt
              rust
              pre-commit
              ;
          }
        );
    in
    {
      formatter = forAllSystems ({ treefmt, ... }: treefmt.config.build.wrapper);

      nixosModules.skein = ./nix/modules/skein;

      nixosConfigurations.sim-node = nixpkgs.lib.nixosSystem {
        system = "x86_64-linux";
        modules = [
          self.nixosModules.skein
          ./hosts/sim-node
        ];
      };

      packages = forAllSystems (
        { pkgs, rust, ... }:
        let
          linuxPackages = import ./nix/kernel.nix pkgs;
        in
        rust.packages
        // {
          batman-adv = linuxPackages.callPackage ./nix/pkgs/batman-adv { };
          batctl = pkgs.callPackage ./nix/pkgs/batman-adv/batctl.nix { };
        }
      );

      devShells = forAllSystems (
        {
          pkgs,
          treefmt,
          rust,
          pre-commit,
          ...
        }:
        {
          # 07 §2. Rust (cargo, rustc, clippy, rustfmt, rust-analyzer, rust-src) comes from rust-toolchain.toml
          # (ADR-074); everything else from the pinned nixpkgs.
          default = pkgs.mkShell {
            packages =
              with pkgs;
              [
                # Rust
                rust.toolchain
                cargo-nextest
                cargo-deny
                protobuf
                pkg-config
                # Formatting and licensing (treefmt with the repository configuration)
                treefmt.config.build.wrapper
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
              ++ pre-commit.enabledPackages;
            shellHook = pre-commit.shellHook;
          };
        }
      );

      checks = forAllSystems (
        {
          system,
          pkgs,
          treefmt,
          rust,
          ...
        }:
        rust.checks
        // {
          devshell = self.devShells.${system}.default;
          inherit (self.packages.${system}) batman-adv batctl;
          vm-smoke = import ./nix/tests/smoke.nix { inherit pkgs; };
          formatting = treefmt.config.build.check self;
          # Internal links and anchors in all Markdown files (S0.11); external links are not fetched.
          docs-links = pkgs.runCommand "docs-links" { nativeBuildInputs = [ pkgs.lychee ]; } ''
            export HOME=$TMPDIR SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt
            cd ${self}
            lychee --offline --include-fragments --no-progress '**/*.md'
            touch $out
          '';
          reuse = pkgs.runCommand "reuse-lint" { nativeBuildInputs = [ pkgs.reuse ]; } ''
            cd ${self}
            reuse lint
            touch $out
          '';
        }
        // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
          eval-sim-node = import ./nix/tests/eval-sim-node.nix {
            inherit pkgs;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          eval-profiles = import ./nix/tests/eval-profiles.nix {
            inherit pkgs;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          regulatory-checks = import ./nix/tests/regulatory {
            inherit pkgs;
            inherit (pkgs) lib;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          profiles-fixture = import ./nix/tests/profiles-fixture.nix {
            inherit pkgs;
            nixosConfiguration = self.nixosConfigurations.sim-node;
          };
          regdb-dfs = import ./nix/tests/regdb-dfs.nix {
            inherit pkgs;
            inherit (pkgs) lib;
          };
        }
      );
    };
}
