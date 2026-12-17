# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Rust workspace build with crane: one package per binary crate, workspace-wide checks (07 §3).
{ pkgs, crane }:
let
  inherit (pkgs) lib;
  craneLib = crane.mkLib pkgs;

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
    version = (lib.importTOML ../Cargo.toml).workspace.package.version;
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
in
{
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
  };
}
