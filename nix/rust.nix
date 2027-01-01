# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Rust workspace build with crane: one package per binary crate, workspace-wide checks (07 §3).
# `crane` and `mkRustBin` (rust-overlay's toolchain builder) are flake inputs, which the flake passes
# in (ADR-099).
{
  pkgs,
  crane,
  mkRustBin,
}:
let
  inherit (pkgs) lib;

  # ADR-074: the latest stable release, pinned by the rust-overlay revision in flake.lock. A function, so crane can
  # build it for any package set (cross builds); mkRustBin makes it without an overlay on nixpkgs (ADR-099).
  toolchainFor = p: (mkRustBin { } p).fromRustupToolchainFile ../rust-toolchain.toml;
  toolchain = toolchainFor pkgs;
  craneLib = (crane.mkLib pkgs).overrideToolchain toolchainFor;

  inherit (lib.importTOML ../Cargo.toml) workspace;
  workspaceDependencies = workspace.dependencies;
  crates = import ./lib/crates.nix { inherit lib; };

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../clippy.toml
      ../deny.toml
      ../.config/nextest.toml
      ../crates
    ];
  };
  # What `cargo build --release -p NAME` never reads of a crate: test code and test data (ADR-176 item 5). The modules
  # in `tests.rs`, `fake_net.rs`, `recorded.rs`, `test_support.rs`, `tests/` and `fakes/` are #[cfg(test)]; `testing`,
  # `fixtures` and `examples` are #[cfg(test)] or cfg(any(test, feature = "test-util")), a feature only
  # dev-dependencies turn on (checks.test-util-dev-only); a crate's `tests/` holds its integration tests and their
  # fixtures, `snapshots/` and `proptest-regressions/` hold test data. A change to these alone rebuilds no binary, no
  # sim-node and no VM test. A production file left out by mistake fails the build (E0583), never silently. The
  # checks of production code (checks.core-purity, checks.test-code-placement) leave out the same names, and
  # checks.test-code-placement keeps test code out of every other file.
  testOnlyDirs = [
    "tests"
    "fakes"
    "snapshots"
    "proptest-regressions"
  ];
  testOnlyFiles = [
    "tests.rs"
    "testing.rs"
    "fixtures.rs"
    "examples.rs"
    "fake_net.rs"
    "recorded.rs"
    "test_support.rs"
  ];
  # The root manifest and lock file, and the crates' sources without their test code and data.
  crateSources =
    names:
    lib.cleanSourceWith {
      src = lib.fileset.toSource {
        root = ../.;
        fileset = lib.fileset.unions (
          [
            ../Cargo.toml
            ../Cargo.lock
          ]
          ++ map (name: ../crates + "/${name}") names
        );
      };
      filter =
        path: type:
        !lib.elem (baseNameOf path) (if type == "directory" then testOnlyDirs else testOnlyFiles);
    };
  # A binary's source (ADR-176 item 4): the crates it compiles (`crates.closure`) and every other member as its
  # manifest with stub targets, as `cargo build --locked -p NAME` reads every member's manifest to check the lock file
  # (without them it fails, "cannot update the lock file": tested 2026-12-30). An edit to a crate thus rebuilds only
  # the binaries that compile it. The stubs are crane's dummy source with whole manifests, as cargo-deny's: crane reads
  # the manifests at evaluation and writes them anew, so of another member only what its manifest declares reaches
  # the source. The crates of the closure then replace their stubs.
  binarySrc =
    name:
    craneLib.mkDummySrc {
      inherit src;
      cleanCargoTomlFilter = _: true;
      extraDummyScript = "cp -rf --no-preserve=mode ${crateSources (closure name)}/. $out";
    };
  closure = crates.closure { inherit manifests workspaceDependencies; };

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
    "skein-sim"
    # Temporary: the static mesh of the sim nodes until skein-radiod (ADR-100).
    "skein-static-mesh"
  ];
  binaryCargoArgs = name: "--locked -p ${name}";

  # ADR-190 item 9 as amended by ADR-198 item 5: the binaries that may contain skein-passphrase, the mesh passphrase's
  # code (checks.passphrase-binaries); a planned one may be listed before it exists, a crate that is no binary or holds
  # no passphrase may not. A binary that needs it joins here in its PR, with its reason.
  passphraseBinaries = [
    # ADR-076 item 3: reads the passphrase file and renders wpa_supplicant's configuration with it.
    "skein-radiod"
    # ADR-190 item 9: reads it, without the validator.
    "skein-gossipd"
    # 07 §6.3: the simulator provisions its nodes and checks their configurations with the validator.
    "skein-sim"
    # ADR-100: radiod's stand-in on the sim nodes, which renders the passphrase as radiod will; S3.04 removes it.
    "skein-static-mesh"
    # ADR-190 item 9: uses the validator; ADR-198 item 5: a client of skein-api, which compiles the validator.
    "skein-dashboard"
  ];
  passphraseLinks = {
    inherit manifests workspaceDependencies;
    binaries = binaryNames;
    allowed = passphraseBinaries;
  };
  holdsPassphrase = lib.filter (crate: lib.elem crates.passphrase (closure crate)) binaryNames;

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

  binary =
    name:
    craneLib.buildPackage (
      commonArgs
      // {
        src = binarySrc name;
        inherit cargoArtifacts cargoVendorDir;
        pname = name;
        # The source is a derivation: crane would read its lock file (for the vendored dependencies) and its manifest
        # (for the description) at evaluation, an import from derivation. Both come from the tree instead.
        cargoToml = ../crates + "/${name}/Cargo.toml";
        cargoExtraArgs = binaryCargoArgs name;
        doCheck = false;
      }
    );

  binaries = lib.genAttrs binaryNames binary;

  # Stable rustdoc only checks that a `compile_fail,E0599` doc test fails to compile, not that it fails with E0599,
  # so a snippet that fails for another reason (a typo, a privacy error) passes. RUSTC_BOOTSTRAP=1 makes rustdoc
  # compare the codes too (#328). Only rustdoc (and the rustc it runs on each snippet) gets it, as cargo's RUSTDOC:
  # set on the whole build, it reaches build scripts too, and proc-macro2's (1.0.107) reruns when it changes and
  # then turns on the unstable `proc_macro_span`, so each switch rebuilds every crate that uses a proc macro. For
  # checks.cargo-doctest-codes and the dev shell (AGENTS.md).
  rustdocCodes = pkgs.writeShellScriptBin "rustdoc-codes" ''RUSTC_BOOTSTRAP=1 exec rustdoc "$@"'';

  # ADR-074: `rust-version` names the toolchain's minor release, so a crate cannot quietly fall behind it.
  rustVersion = lib.versions.majorMinor toolchain.version;

  # Every crate's manifest, keyed by directory name (members = ["crates/*"]).
  manifests = lib.mapAttrs (crate: _: lib.importTOML (../crates + "/${crate}/Cargo.toml")) (
    lib.filterAttrs (_: type: type == "directory") (builtins.readDir ../crates)
  );
  inherit (crates) depTables isInherited;

  # Every crate's `src/` as nix/lib/crates.nix reads it: a Rust file's text under its name, a directory's tree under
  # its name. Lazy, so a rule reads only the crates it checks.
  rustTree =
    dir:
    let
      isRust = name: type: type == "directory" || (type == "regular" && lib.hasSuffix ".rs" name);
      read =
        name: type:
        if type == "directory" then rustTree (dir + "/${name}") else builtins.readFile (dir + "/${name}");
    in
    lib.mapAttrs read (lib.filterAttrs isRust (builtins.readDir dir));
  sourceTrees = {
    sources = lib.mapAttrs (crate: _: rustTree (../crates + "/${crate}/src")) manifests;
    inherit testOnlyDirs testOnlyFiles;
  };
  coreFiles = crates.coreFiles sourceTrees;
  productionFiles = crates.productionFiles sourceTrees;
  cores = lib.unique (map (file: file.crate) coreFiles);

  # Every dependency is declared once in [workspace.dependencies], so the workspace has one version of each
  # (AGENTS.md); a crate writes `name.workspace = true` and may only add features.
  notInherited = lib.concatLists (
    lib.mapAttrsToList (
      crate: manifest:
      map (dep: "crates/${crate}: ${dep}") (
        lib.concatMap (table: lib.attrNames (lib.filterAttrs (_: spec: !isInherited spec) table)) (
          depTables [ "dependencies" "dev-dependencies" "build-dependencies" ] manifest
        )
      )
    ) manifests
  );

  # ADR-075 item 4, a list per crate since ADR-114 item 4, for every pure crate and daemon core since ADR-188 (a new one
  # joins here with its list): each of these crates has its direct dependencies (normal, build and target-specific) on
  # its list. The pure crates get no async runtime, HTTP, protobuf, netlink, GStreamer or systemd, and the Skein crates they
  # depend on keep the direction of ADR-075 item 3 and ADR-114 item 3. Adding a crate to a list is reviewed in its PR
  # with the ADR-081 vetting (an ADR only where ADR-081 item 4 asks for one); transitive dependencies come only through
  # these.
  allowedDeps = {
    # ADR-075: pure and synchronous.
    skein-common = [
      "serde"
      "thiserror"
      # ADR-094: text forms of enums, a compile-time derive.
      "strum"
      # ADR-095: lists with at least one element.
      "vec1"
      # S2.32, vetted in its PR (ADR-081 item 5): the hex digits of MACs.
      "hex"
    ];
    # ADR-114: the simulator's model, pure and synchronous as skein-common; of the Skein crates, skein-common, the
    # validator and the node settings (ADR-190).
    skein-sim-model = [
      "skein-common"
      # ADR-190 item 5: the validator, for a run's verdicts (`check`) and sim-rng-v1's keystream (ADR-101).
      "skein-config"
      # ADR-190 item 2: the node settings, for the scenarios' node.toml files (ADR-090).
      "skein-settings"
      "serde"
      "thiserror"
      # ADR-091: scenario files are TOML.
      "toml"
      # ADR-094: text forms of enums.
      "strum"
      # ADR-103: routes are GeoJSON.
      "geojson"
      # ADR-101: sim-rng-v1 derives its keys with SHA-256.
      "sha2"
      # ADR-173: Student's t quantile of a comparison across runs, vetted in #385's PR.
      "statrs"
    ];
    # ADR-075 item 3: prost types only, and no Skein crate. `prost` joins with the first message (S4.01).
    skein-proto = [ "prost-build" ];
    # ADR-177 item 3: the daemons' API bodies, pure: serde wire types over skein-common's vocabulary, the validator's
    # and the cores' kinds (ADR-198), their text forms derived with strum (ADR-094). `serde_json` only in its tests.
    skein-api = [
      "skein-common"
      # ADR-198: the conversions from the validator's types stay here.
      "skein-config"
      # ADR-198 item 2: the bodies carry the cores' own kinds, and skein-api converts from the cores' types.
      "skein-radio-core"
      "serde"
      "strum"
      "thiserror"
    ];
    # ADR-175 item 2: radiod's core, pure and synchronous; no skein-api (item 7). Vetted in S3.01j's PR.
    skein-radio-core = [
      "skein-common"
      # ADR-190 item 9: radiod uses the validator; its core takes the validator's plans and verdicts.
      "skein-config"
      # ADR-094: text forms of the reasons' kinds, a compile-time derive.
      "strum"
      # AGENTS.md *Errors*: a run report that names no action of its plan, a compile-time derive (S3.01p).
      "thiserror"
    ];
    # ADR-190 item 5: the validator, pure and synchronous (ADR-075).
    skein-config = [
      "skein-common"
      "skein-passphrase"
      "skein-profiles"
      "skein-settings"
      # ADR-078: chan-seq-v1 (SHA-256 seed, ChaCha20 keystream), RustCrypto (S1.05); node-id-v1's SHA-256 (ADR-079).
      "chacha20"
      "sha2"
      # S2.32, vetted in its PR (ADR-081 item 5): the hex digits of machine IDs.
      "hex"
      # ADR-094: text forms of enums, a compile-time derive.
      "strum"
      "thiserror"
    ];
    # ADR-190 item 2: the node settings, pure and synchronous (ADR-075); of the Skein crates, skein-common.
    skein-settings = [
      "skein-common"
      "serde"
      "strum"
      "thiserror"
      # ADR-077: node.toml and defaults.toml are parsed here (S1.04b).
      "toml"
    ];
    # ADR-190 item 3: the profile data, pure and synchronous (ADR-075); of the Skein crates, skein-common.
    skein-profiles = [
      "skein-common"
      "serde"
      # ADR-076: profiles.json is parsed here.
      "serde_json"
      "strum"
      "thiserror"
    ];
    # ADR-190 item 4: the mesh passphrase, wiped when dropped (ADR-115); no Skein crate.
    skein-passphrase = [
      "thiserror"
      "zeroize"
    ];
    # ADR-075 item 2, ADR-206: what the daemons share. No netlink, zbus (skein-systemd), GStreamer, skein-api,
    # skein-config or skein-passphrase: a daemon's shell takes those itself.
    skein-runtime = [
      # ADR-095: the drain's failures, at least one; ADR-094: text forms, with strum.
      "skein-common"
      "strum"
      "thiserror"
      # ADR-157 item 5: the tasks, their stop and their handles.
      "tokio"
      "tokio-util"
      "tracing"
      "tracing-subscriber"
      # ADR-206: journald, and sd_notify(3) for READY, STOPPING and the watchdog.
      "tracing-journald"
      "sd-notify"
    ];
    # ADR-186: systemd over D-Bus, for skein-sim and radiod; no netlink and nothing of the simulator.
    skein-systemd = [
      "futures"
      "skein-common"
      "strum"
      "thiserror"
      # ADR-199: the job wait's bound (ADR-192 item 2), with tokio's `time`, which zbus's `tokio` feature builds.
      "tokio"
      "zbus"
    ];
    # ADR-178 item 5: Skein's netlink requests and their parsing; no simulator crate, D-Bus, TLS or plotting. An
    # adapter, so ADR-188 item 2 does not require a list; it keeps ADR-178's, as skein-systemd keeps ADR-186's.
    skein-netlink = [
      "futures"
      "genetlink"
      "netlink-packet-core"
      "netlink-packet-generic"
      # The kernel's errnos, read once; in the graph through rtnetlink (ADR-168 item 1).
      "nix"
      "rtnetlink"
      "skein-common"
      # ADR-212, amending ADR-178 item 5: `NetlinkSocket`'s `VariantArray` (ADR-094), a compile-time derive
      # skein-common builds already.
      "strum"
      "thiserror"
      "tokio"
      "tokio-util"
      "tracing"
      "wl-nl80211"
      # ADR-178 item 6: optional, turned on by `test-util` alone.
      "hex"
      "proptest"
      "tracing-subscriber"
    ];
  };
  directDeps =
    crate:
    lib.concatMap lib.attrNames (depTables [ "dependencies" "build-dependencies" ] manifests.${crate});
  extraDeps = lib.filterAttrs (_: extra: extra != [ ]) (
    lib.mapAttrs (crate: allowed: lib.subtractLists allowed (directDeps crate)) allowedDeps
  );

  # A check of rules over the manifests or sources (nix/lib/crates.nix): its summary when none fails, else each
  # failure and what the rules ask.
  manifestCheck =
    name:
    {
      failures,
      summary,
      rules,
    }:
    let
      echo = lines: lib.concatMapStrings (line: "echo ${lib.escapeShellArg line}\n") lines;
    in
    pkgs.runCommand name { } (
      if failures == [ ] then
        ''
          ${echo summary}
          touch $out
        ''
      else
        ''
          {
          ${echo (map (failure: failure.message) failures ++ rules)}
          } >&2
          exit 1
        ''
    );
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

  checks = {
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
          extraDummyScript = "cp ${../deny.toml} $out/deny.toml";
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
    workspace-deps = pkgs.runCommand "workspace-deps" { } (
      if notInherited == [ ] then
        ''
          echo 'all dependencies of ${toString (lib.length (lib.attrNames manifests))} crates come from [workspace.dependencies]'
          touch $out
        ''
      else
        ''
          echo 'Declare these in the root [workspace.dependencies] and use `name.workspace = true` (AGENTS.md):' >&2
          ${lib.concatMapStrings (entry: "echo ${lib.escapeShellArg "  ${entry}"} >&2\n") notInherited}
          exit 1
        ''
    );
    crate-deps = pkgs.runCommand "crate-deps" { } (
      if extraDeps == { } then
        lib.concatMapStrings (crate: ''
          echo ${lib.escapeShellArg "${crate}: ${toString (lib.length (directDeps crate))} dependencies, all on its list"}
        '') (lib.attrNames allowedDeps)
        + ''
          touch $out
        ''
      else
        lib.concatMapStrings (crate: ''
          echo ${lib.escapeShellArg "crates/${crate}: not on its list in nix/rust.nix: ${toString extraDeps.${crate}}"} >&2
        '') (lib.attrNames extraDeps)
        + ''
          echo 'Each crate with a list depends only on what it allows (ADR-075, ADR-114): runtime code belongs in' >&2
          echo 'skein-runtime, the daemon crates or skein-sim. A crate that is needed joins the list in the same PR,' >&2
          echo 'with the ADR-081 vetting.' >&2
          exit 1
        ''
    );
    test-util-dev-only = manifestCheck "test-util-dev-only" {
      failures = crates.testUtilFailures { inherit manifests workspaceDependencies; };
      summary = [
        "test-util: turned on by dev-dependencies only, in ${toString (lib.length (lib.attrNames manifests))} crates"
      ];
      rules = [
        "Only [dev-dependencies] turn on a test-util feature (ADR-176 item 6), so no binary compiles test helpers:"
        "feature unification hides one turned on by a normal dependency in workspace builds. A crate's own test-util"
        "feature may turn on its dependencies' test-util."
      ];
    };
    core-purity = manifestCheck "core-purity" {
      failures = crates.corePurityFailures sourceTrees;
      summary = [
        "${toString (lib.length coreFiles)} production files of ${toString cores}:"
        "none names std::${lib.concatStringsSep ", std::" crates.systemModules}"
      ];
      rules = [
        "A daemon's core opens no file or socket, starts no thread or process, reads no environment variable and"
        "uses no platform's own module, std::os (ADR-175 item 2): its shell does, and passes in what it got. Addresses"
        "are core::net's types. Comments and literals are left out, and test code by the names the binaries' sources"
        "leave it out by (testOnlyDirs, testOnlyFiles)."
      ];
    };
    test-code-placement = manifestCheck "test-code-placement" {
      failures = crates.testPlacementFailures sourceTrees;
      summary = [
        "${toString (lib.length productionFiles)} production files of ${toString (lib.length (lib.attrNames manifests))}"
        "crates: no test-gated item but the declarations of their test modules"
      ];
      rules = [
        "Test code sits in the files the binaries' sources leave out (ADR-176 item 5: testOnlyDirs, testOnlyFiles), so"
        "a test-only edit rebuilds no binary. A production file declares its modules of test code, as"
        "#[cfg(test)] mod tests; or #[cfg(any(test, feature = \"test-util\"))] pub mod testing;, and holds no other"
        "cfg(test), cfg(doctest) or test-util item, cfg_attr or cfg!, and no #[test], #[tokio::test], #[rstest] or"
        "#[should_panic]: a test helper goes in its module's testing.rs or tests.rs, an inherent impl there keeps the"
        "item's callers and its access to the module's private items, and a derive only tests use becomes an impl"
        "there. not(test) is production code's only in an inner attribute, a whole module's lint level. Comments and"
        "literals are left out."
      ];
    };
    passphrase-binaries = manifestCheck "passphrase-binaries" {
      failures = crates.passphraseFailures passphraseLinks;
      summary = [
        "${crates.passphrase} in ${toString holdsPassphrase}, all on the list;"
        "not in ${toString (lib.subtractLists holdsPassphrase binaryNames)}"
      ];
      rules = [
        "Only the binaries on passphraseBinaries in nix/rust.nix may contain skein-passphrase (ADR-190 item 9, ADR-198"
        "item 5): radiod and gossipd read the passphrase (ADR-076 item 3), the simulator and its static mesh provision"
        "and configure the sim nodes (ADR-100), the dashboard uses the validator, and each skein-api client, which"
        "joins the list in its PR, compiles the validator through skein-api (ADR-198 item 5). A binary that needs it"
        "joins the list in its PR, with its reason; any other reaches it by mistake, through the chain named above. The"
        "list names no crate that is no binary or holds no passphrase; a planned binary may be listed before it exists."
      ];
    };
  };
}
