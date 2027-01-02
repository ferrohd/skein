# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Rust workspace build with crane: one package per binary crate (07 §3), the sources in sources.nix, the workspace's
# checks in checks.nix, the rules over the manifests in policy.nix. `crane` and `mkRustBin` (rust-overlay's toolchain
# builder) are flake inputs, which the flake passes in (ADR-099).
{
  pkgs,
  crane,
  mkRustBin,
}:
let
  inherit (pkgs) lib;

  # ADR-074: the latest stable release, pinned by the rust-overlay revision in flake.lock. A function, so crane can
  # build it for any package set (cross builds); mkRustBin makes it without an overlay on nixpkgs (ADR-099).
  toolchainFor = p: (mkRustBin { } p).fromRustupToolchainFile ../../../rust-toolchain.toml;
  toolchain = toolchainFor pkgs;
  craneLib = (crane.mkLib pkgs).overrideToolchain toolchainFor;

  inherit (lib.importTOML ../../../Cargo.toml) workspace;
  workspaceDependencies = workspace.dependencies;
  crates = import ./crates.nix { inherit lib; };

  # Every crate's manifest, keyed by directory name (members = ["crates/*"]).
  manifests = lib.mapAttrs (crate: _: lib.importTOML (../../../crates + "/${crate}/Cargo.toml")) (
    lib.filterAttrs (_: type: type == "directory") (builtins.readDir ../../../crates)
  );
  sources = import ./sources.nix {
    inherit
      lib
      craneLib
      crates
      manifests
      workspaceDependencies
      ;
  };
  inherit (sources)
    src
    binarySrc
    exampleSrc
    closure
    ;

  cargoVendorDir = craneLib.vendorCargoDeps { inherit src; };

  commonArgs = {
    inherit src;
    pname = "skein";
    inherit (workspace.package) version;
    strictDeps = true;
    nativeBuildInputs = [ pkgs.protobuf ];
  };

  binaryNames = [
    "skeinctl"
    "skein-radiod"
    "skein-sim"
    # Temporary: the static mesh of the sim nodes until skein-radiod (ADR-100).
    "skein-static-mesh"
  ];
  binaryCargoArgs = name: "--locked -p ${name}";

  # Packages: release profile. The dependency build runs each binary's own command, as `cargo build -p NAME` resolves
  # features for NAME's graph alone: after a workspace-wide build, each binary compiled 10–33 dependencies again (CI
  # run 51923660946). Nothing in release runs clippy or tests, so no `check --all-targets` and no `test --no-run`,
  # about 60% of the build (CI run 51695097238).
  cargoArtifacts = craneLib.buildDepsOnly (
    commonArgs
    // {
      doCheck = false;
      buildPhaseCargoCommand = lib.concatMapStringsSep "\n" (
        name: "cargoWithProfile build ${binaryCargoArgs name}"
      ) binaryNames;
    }
  );

  # A release package of `crate` that `cargoExtraArgs` builds from `source`, on the binaries' dependency build.
  buildFrom =
    {
      pname,
      crate,
      source,
      cargoExtraArgs,
    }:
    craneLib.buildPackage (
      commonArgs
      // {
        src = source;
        inherit
          cargoArtifacts
          cargoVendorDir
          pname
          cargoExtraArgs
          ;
        # The source is a derivation: crane would read its lock file (for the vendored dependencies) and its manifest
        # (for the description) at evaluation, an import from derivation. Both come from the tree instead.
        cargoToml = ../../../crates + "/${crate}/Cargo.toml";
        doCheck = false;
      }
    );
  binary =
    name:
    buildFrom {
      pname = name;
      crate = name;
      source = binarySrc name;
      cargoExtraArgs = binaryCargoArgs name;
    };

  binaries = lib.genAttrs binaryNames binary;

  # An example program of a crate, which a VM test runs; it builds the dependencies its dev-dependencies' features
  # need beyond the binaries' dependency build.
  example =
    crate: name:
    buildFrom {
      pname = name;
      inherit crate;
      source = exampleSrc crate;
      cargoExtraArgs = "--locked -p ${crate} --example ${name}";
    };

  # Stable rustdoc only checks that a `compile_fail,E0599` doc test fails to compile, not that it fails with E0599,
  # so a snippet that fails for another reason (a typo, a privacy error) passes. RUSTC_BOOTSTRAP=1 makes rustdoc
  # compare the codes too (#328). Only rustdoc (and the rustc it runs on each snippet) gets it, as cargo's RUSTDOC:
  # set on the whole build, it reaches build scripts too, and proc-macro2's (1.0.107) reruns when it changes and
  # then turns on the unstable `proc_macro_span`, so each switch rebuilds every crate that uses a proc macro. For
  # checks.cargo-doctest-codes and the dev shell (AGENTS.md).
  rustdocCodes = pkgs.writeShellScriptBin "rustdoc-codes" ''RUSTC_BOOTSTRAP=1 exec rustdoc "$@"'';
in
{
  inherit toolchain rustdocCodes;

  packages = binaries // {
    # All Skein binaries in one output (used by the aarch64 CI job, S0.08).
    default = pkgs.symlinkJoin {
      name = "skein-${commonArgs.version}";
      paths = lib.attrValues binaries;
    };
  };

  # Example programs the VM tests run; in no image.
  examples = {
    # The `wpa-supplicant` VM test times the `wpa_supplicant@` units' commands with it (ADR-192, ADR-228).
    unit-job = example "skein-systemd" "unit-job";
  };

  checks =
    import ./checks.nix {
      inherit
        pkgs
        lib
        craneLib
        commonArgs
        cargoVendorDir
        src
        toolchain
        workspace
        rustdocCodes
        ;
    }
    // import ./policy.nix {
      inherit
        pkgs
        lib
        crates
        manifests
        workspaceDependencies
        binaryNames
        closure
        ;
    };
}
