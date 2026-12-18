# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Rust workspace build with crane: one package per binary crate, workspace-wide checks (07 §3).
{ pkgs, crane }:
let
  inherit (pkgs) lib;

  # ADR-074: the latest stable release, pinned by the rust-overlay revision in flake.lock. A function, so crane can
  # build it for any package set (cross builds).
  toolchainFor = p: p.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
  toolchain = toolchainFor pkgs;
  craneLib = (crane.mkLib pkgs).overrideToolchain toolchainFor;

  workspace = (lib.importTOML ../Cargo.toml).workspace;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../deny.toml
      ../.config/nextest.toml
      ../crates
    ];
  };

  commonArgs = {
    inherit src;
    pname = "skein";
    inherit (workspace.package) version;
    strictDeps = true;
    nativeBuildInputs = [ pkgs.protobuf ];
  };

  cargoArtifacts = craneLib.buildDepsOnly commonArgs;

  binary =
    name:
    craneLib.buildPackage (
      commonArgs
      // {
        inherit cargoArtifacts;
        pname = name;
        cargoExtraArgs = "--locked -p ${name}";
        doCheck = false;
      }
    );

  binaries = {
    skeinctl = binary "skeinctl";
  };

  # ADR-074: `rust-version` names the toolchain's minor release, so a crate cannot quietly fall behind it.
  rustVersion = lib.versions.majorMinor toolchain.version;
in
{
  inherit toolchain;

  packages = binaries // {
    # All Skein binaries in one output (used by the aarch64 CI job, S0.08).
    default = pkgs.symlinkJoin {
      name = "skein-${commonArgs.version}";
      paths = lib.attrValues binaries;
    };
  };

  checks = {
    cargo-clippy = craneLib.cargoClippy (
      commonArgs
      // {
        inherit cargoArtifacts;
        cargoClippyExtraArgs = "--workspace --all-targets -- -D warnings";
      }
    );
    cargo-nextest = craneLib.cargoNextest (
      commonArgs
      // {
        inherit cargoArtifacts;
        cargoNextestExtraArgs = "--workspace";
      }
    );
    # Advisories need network access and run in CI outside the sandbox (S0.07).
    cargo-deny = craneLib.cargoDeny commonArgs;
    rust-version = pkgs.runCommand "rust-version" { } (
      if (workspace.package.rust-version or null) == rustVersion then
        "touch $out"
      else
        ''
          echo 'Cargo.toml: workspace.package.rust-version must be "${rustVersion}" (toolchain ${toolchain.version}, ADR-074).' >&2
          exit 1
        ''
    );
  };
}
