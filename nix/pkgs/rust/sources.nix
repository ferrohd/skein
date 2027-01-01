# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The sources of the crane build (ADR-176): the workspace's whole source, for the dependency builds and the
# workspace-wide checks, and each binary's own, from the crates it compiles without their test code and data.
{
  lib,
  craneLib,
  crates,
  manifests,
  workspaceDependencies,
}:
let
  src = lib.fileset.toSource {
    root = ../../..;
    fileset = lib.fileset.unions [
      ../../../Cargo.toml
      ../../../Cargo.lock
      ../../../clippy.toml
      ../../../deny.toml
      ../../../.config/nextest.toml
      ../../../crates
    ];
  };
  # What `cargo build --release -p NAME` never reads of a crate: test code and test data (ADR-176 item 5). The modules
  # in `tests.rs`, `fake_net.rs`, `recorded.rs`, `test_support.rs`, `tests/` and `fakes/` are #[cfg(test)]; `testing`,
  # `fixtures` and `examples` are #[cfg(test)] or cfg(any(test, feature = "test-util")), a feature only
  # dev-dependencies turn on (checks.test-util-dev-only); a crate's `tests/` holds its integration tests and their
  # fixtures, `snapshots/` and `proptest-regressions/` hold test data. A change to these alone rebuilds no binary, no
  # sim-node and no VM test. A production file left out by mistake fails the build (E0583), never silently; test code in
  # a production file only costs rebuilds, which review keeps out (AGENTS.md, ADR-221 item 2).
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
        root = ../../..;
        fileset = lib.fileset.unions (
          [
            ../../../Cargo.toml
            ../../../Cargo.lock
          ]
          ++ map (name: ../../../crates + "/${name}") names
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

in
{
  inherit
    src
    testOnlyDirs
    testOnlyFiles
    binarySrc
    closure
    ;
}
