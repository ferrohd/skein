# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The workspace's Rust checks (07 §2): clippy, nextest, the doc tests, rustdoc, the public APIs' foreign types,
# cargo-deny and the toolchain's release, in the dev profile and with every warning denied.
{
  pkgs,
  lib,
  craneLib,
  commonArgs,
  cargoVendorDir,
  src,
  toolchain,
  workspace,
  rustdocCodes,
}:
let
  # Checks: dev profile, as a local `cargo nextest run`, so overflow checks and debug assertions are on.
  checkArgs = commonArgs // {
    CARGO_PROFILE = "dev";
  };
  # Any warning of our crates fails a check: rustc, clippy and Cargo's own lints (unused dependencies, …). Not set
  # on the dependency build, which crane compiles against stub sources where every dependency looks unused.
  strictCheckArgs = checkArgs // {
    cargoArtifacts = craneLib.buildDepsOnly (
      checkArgs
      // {
        # `check` instead of `build`, whose artefacts no check used: clippy reuses `check --all-targets`, nextest and
        # the doc tests `test --no-run`, and `cargo doc` needs check-mode dependencies without the dev-dependencies'
        # features, which only a plain `check` makes (without them it built 29 dependencies again, measured
        # 2026-12-26).
        cargoBuildCommand = "cargoWithProfile check";
      }
    );
    CARGO_BUILD_WARNINGS = "deny";
    # Nothing builds on a check's target directory, so it is not installed: installed, it made each output reference
    # the toolchain and the dependency build, a closure of about 1.6 GiB for an output of a few MiB.
    doInstallCargoArtifacts = false;
  };

  # ADR-074: `rust-version` names the toolchain's minor release, so a crate cannot quietly fall behind it.
  rustVersion = lib.versions.majorMinor toolchain.version;
in
{
  cargo-clippy = craneLib.cargoClippy (
    strictCheckArgs
    // {
      cargoClippyExtraArgs = "--workspace --all-targets";
    }
  );
  cargo-nextest = craneLib.cargoNextest (
    strictCheckArgs
    // {
      cargoNextestExtraArgs = "--workspace --profile ci";
      # Property tests are deterministic here, because Nix caches a passing result: a random seed would make the
      # cached verdict a matter of luck. Local runs keep random seeds and record new failures in
      # `proptest-regressions/`, which are committed. Any fixed value works; changing it re-samples the cases.
      PROPTEST_RNG_SEED = "0";
      # The snapshot tests only compare: a snapshot that differs from its `.snap` file, or has none, fails its test,
      # and no `.snap.new` is written (insta's default, `auto`, writes one unless it sees `CI`, which the sandbox does
      # not set). Snapshots are updated locally, with `cargo insta review`.
      INSTA_UPDATE = "no";
    }
  );
  # nextest does not run doc tests (e.g. `compile_fail` proofs that a method does not exist).
  cargo-doctest = craneLib.cargoDocTest (
    strictCheckArgs
    // {
      cargoTestExtraArgs = "--workspace";
    }
  );
  # The doc tests again, with their error codes compared (`rustdocCodes`): cargo-doctest passes a snippet that
  # fails with another code (#328; owner decision 2026-12-24: a check of its own, so cargo-doctest keeps the stable
  # toolchain's behaviour, ADR-074).
  cargo-doctest-codes = craneLib.cargoDocTest (
    strictCheckArgs
    // {
      pname = "skein-codes";
      cargoTestExtraArgs = "--workspace";
      RUSTDOC = lib.getExe rustdocCodes;
    }
  );
  # Links in doc comments, private items' included: a link that does not resolve, or public docs that link a private
  # item, is a rustdoc warning and fails the check (CARGO_BUILD_WARNINGS covers rustdoc too).
  cargo-doc = craneLib.cargoDoc (
    strictCheckArgs
    // {
      cargoDocExtraArgs = "--workspace --no-deps --document-private-items";
    }
  );
  # skein-runtime with none of its features, with each alone, and with both for its docs (ADR-206 item 7), warnings
  # denied: cargo-clippy and cargo-doc build it with the features its dependents turn on, and its own tests with
  # both, so without this check no feature set but those would be compiled, and no doc of a feature checked, before
  # a crate turns it on.
  cargo-features = craneLib.mkCargoDerivation (
    strictCheckArgs
    // {
      pname = "skein-features";
      buildPhaseCargoCommand = ''
        cargoWithProfile clippy --locked -p skein-runtime --no-default-features
        cargoWithProfile clippy --locked -p skein-runtime --no-default-features --features server
        cargoWithProfile clippy --locked -p skein-runtime --no-default-features --features client
        cargoWithProfile doc --locked -p skein-runtime --features server,client --no-deps --document-private-items
      '';
    }
  );
  # No foreign type in a crate's public API but those its allow-list names (#976).
  public-api-foreign = lib.callPackageWith (
    pkgs
    // {
      inherit craneLib strictCheckArgs rustdocCodes;
    }
  ) ../../checks/public-api-foreign { };
  # Advisories need network access and run in CI outside the sandbox (S0.07).
  cargo-deny = craneLib.cargoDeny (
    commonArgs
    // {
      # Bans, licences and sources read only the manifests, Cargo.lock and deny.toml: crane's dummy source, plus
      # deny.toml. Its manifests stay whole: crane's default cleaning drops `publish`, and as public crates ours
      # failed the licences (unlicensed: [licenses.private] skips private crates) and the bans (wildcards:
      # allow-wildcard-paths applies to private crates).
      src = craneLib.mkDummySrc {
        inherit src;
        cleanCargoTomlFilter = _: true;
        extraDummyScript = "cp ${../../../deny.toml} $out/deny.toml";
      };
      # From the source: reading the dummy source's Cargo.lock would be an import from derivation.
      inherit cargoVendorDir;
      # A skip that matches no duplicate any more fails, so deny.toml's skips go once their users have moved (S3.01t).
      cargoDenyChecks = "-D unmatched-skip bans licenses sources";
    }
  );
  rust-version = pkgs.runCommand "rust-version" { } (
    if (workspace.package.rust-version or null) == rustVersion then
      "touch $out"
    else
      ''
        echo 'Cargo.toml: workspace.package.rust-version must be "${rustVersion}" (toolchain ${toolchain.version}, ADR-074).' >&2
        exit 1
      ''
  );
}
