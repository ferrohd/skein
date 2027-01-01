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
  # fixtures, `examples/` its example programs (`exampleSrc` below), `snapshots/` and `proptest-regressions/` hold test
  # data. A change to these alone rebuilds no binary, no sim-node and no VM test but for an example, which rebuilds
  # itself and the VM test that runs it. A production file left out by mistake fails the build (E0583), never silently;
  # test code in a production file only costs rebuilds, which review keeps out (AGENTS.md, ADR-221 item 2).
  testOnlyDirs = [
    "tests"
    "fakes"
    "examples"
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
  # Of the test code, the modules `test-util` turns on too, as an example's dev-dependencies may.
  testUtilFiles = [
    "testing.rs"
    "fixtures.rs"
    "examples.rs"
  ];
  # The root manifest and lock file, and the crates' sources without the test code and data `leftOut` names: its
  # `dirs` and `files` by name, but the directories `keep` lists.
  crateSourcesWithout =
    leftOut: names:
    let
      kept = map toString (leftOut.keep or [ ]);
    in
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
        if type == "directory" then
          lib.elem path kept || !lib.elem (baseNameOf path) leftOut.dirs
        else
          !lib.elem (baseNameOf path) leftOut.files;
    };
  # The crates' sources without their test code and data.
  crateSources = crateSourcesWithout {
    dirs = testOnlyDirs;
    files = testOnlyFiles;
  };
  # A binary's source (ADR-176 item 4): the crates it compiles (`crates.closure`) and every other member as its
  # manifest with stub targets, as `cargo build --locked -p NAME` reads every member's manifest to check the lock file
  # (without them it fails, "cannot update the lock file": tested 2026-12-30). An edit to a crate thus rebuilds only
  # the binaries that compile it. The stubs are crane's dummy source with whole manifests, as cargo-deny's: crane reads
  # the manifests at evaluation and writes them anew, so of another member only what its manifest declares reaches
  # the source. The crates of the closure then replace their stubs.
  binarySrc = name: dummySrcWith (crateSources (closure name));
  # crane's dummy source of the workspace, whose stubs `sources` replace.
  dummySrcWith =
    sources:
    craneLib.mkDummySrc {
      inherit src;
      cleanCargoTomlFilter = _: true;
      extraDummyScript = "cp -rf --no-preserve=mode ${sources}/. $out";
    };
  closure = crates.closure { inherit manifests workspaceDependencies; };

  # An example program's source (`cargo build --example NAME`), which a VM test runs: the crates it compiles, its
  # crate's and its crate's dev-dependencies' closures, as a binary's source, so an edit to another crate does not
  # rebuild it. An example builds with its crate's dev-dependencies and their features, `test-util` among them: their
  # test-util modules stay, and of the examples, its crate's `examples/` alone; no `tests/`, as no test-util module of
  # these crates reads one.
  exampleCrates =
    crate:
    lib.unique (
      lib.concatMap closure (
        [ crate ]
        ++ lib.filter (name: manifests ? ${name}) (
          lib.concatMap lib.attrNames (crates.depTables [ "dev-dependencies" ] manifests.${crate})
        )
      )
    );
  exampleSrc =
    crate:
    dummySrcWith (
      crateSourcesWithout {
        dirs = testOnlyDirs;
        files = lib.subtractLists testUtilFiles testOnlyFiles;
        keep = [ (../../../crates + "/${crate}/examples") ];
      } (exampleCrates crate)
    );

in
{
  inherit
    src
    testOnlyDirs
    testOnlyFiles
    binarySrc
    exampleSrc
    closure
    ;
}
