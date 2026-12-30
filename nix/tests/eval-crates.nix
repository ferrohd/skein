# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S3.01e, ADR-176): the rules of nix/lib/crates.nix on a seeded workspace shaped like
# Skein's, with crates in every layer, two of them executables.
# - As seeded, it keeps every rule: its dev-dependencies turn on test-util, skein-sim-model's on
#   itself included, and skein-sim-model's test-util turns on skein-common's.
# - Each case changes it once and must fail exactly the rules it names, on the crates it names:
#   checks.crate-layers (no-layer, direction, no-list) and checks.test-util-dev-only
#   (test-util-dependency, test-util-feature).
# - A binary's closure holds the crates its normal and build path dependencies reach, a target
#   table's included, and none of its dev-dependencies.
{ pkgs, lib }:
let
  crates = import ../lib/crates.nix { inherit lib; };
  inherit (crates) layer;

  inherited = {
    workspace = true;
  };
  testUtil = inherited // {
    features = [ "test-util" ];
  };
  linux = "cfg(target_os = \"linux\")";

  seeded = {
    workspaceDependencies =
      lib.genAttrs
        [
          "skein-common"
          "skein-proto"
          "skein-sim-model"
          "skein-runtime"
          "skein-sim-testbed"
          "skein-sim"
          "skeinctl"
          "skein-bench"
        ]
        (crate: {
          path = "crates/${crate}";
        })
      // {
        serde = "1";
        prost-build = "0.14";
        tokio = {
          version = "1";
          default-features = false;
        };
      };
    manifests = {
      skein-common = {
        dependencies.serde = inherited;
        features.test-util = [ ];
      };
      skein-proto.build-dependencies.prost-build = inherited;
      skein-sim-model = {
        dependencies = {
          skein-common = inherited;
          serde = inherited;
        };
        features.test-util = [ "skein-common/test-util" ];
        dev-dependencies = {
          skein-common = testUtil;
          skein-sim-model = testUtil;
        };
      };
      skein-runtime.dependencies = {
        skein-common = inherited;
        tokio = inherited;
      };
      skein-sim-testbed = {
        dependencies = {
          skein-sim-model = inherited;
          skein-runtime = inherited;
        };
        target.${linux}.dependencies.skein-proto = inherited;
        dev-dependencies.tokio = testUtil;
      };
      skein-sim = {
        dependencies = {
          skein-sim-testbed = inherited;
          skein-sim-model = inherited;
        };
        dev-dependencies.skein-sim-model = testUtil;
      };
      skeinctl = {
        dependencies.skein-common = inherited;
        build-dependencies.skein-proto = inherited;
        dev-dependencies.skein-sim-model = testUtil;
      };
    };
    layers = {
      skein-common = layer.vocabulary;
      skein-proto = layer.vocabulary;
      skein-sim-model = layer.pureLibraries;
      skein-runtime = layer.adapters;
      skein-sim-testbed = layer.shellLibraries;
      skein-sim = layer.executables;
      skeinctl = layer.executables;
    };
    allowedDeps = lib.genAttrs [ "skein-common" "skein-proto" "skein-sim-model" "skein-runtime" ] (
      _: [ ]
    );
  };
  seededWith = lib.recursiveUpdate seeded;
  seededWithout = attr: names: seeded // { ${attr} = removeAttrs seeded.${attr} names; };

  cases = [
    {
      name = "as seeded: test-util from dev-dependencies, skein-sim-model's on itself, and from skein-sim-model's test-util";
      workspace = seeded;
      want = [ ];
    }
    {
      name = "an upward normal dependency";
      workspace = seededWith { manifests.skein-sim-model.dependencies.skein-runtime = inherited; };
      want = [ "skein-sim-model: direction" ];
    }
    {
      name = "an upward dev-dependency";
      workspace = seededWith { manifests.skein-common.dev-dependencies.skein-sim-model = testUtil; };
      want = [ "skein-common: direction" ];
    }
    {
      name = "an upward build-dependency";
      workspace = seededWith { manifests.skein-proto.build-dependencies.skein-sim-model = inherited; };
      want = [ "skein-proto: direction" ];
    }
    {
      name = "an upward dependency in a target table";
      workspace = seededWith {
        manifests.skein-common.target.${linux}.dependencies.skein-runtime = inherited;
      };
      want = [ "skein-common: direction" ];
    }
    {
      name = "an upward dependency by a path written in the crate";
      workspace = seededWith {
        manifests.skein-sim-model.dependencies.skein-runtime.path = "../skein-runtime";
      };
      want = [ "skein-sim-model: direction" ];
    }
    {
      name = "a dependency within the same layer";
      workspace = seededWith { manifests.skein-common.dependencies.skein-proto = inherited; };
      want = [ "skein-common: direction" ];
    }
    {
      name = "an executable depending on an executable";
      workspace = seededWith { manifests.skein-sim.dependencies.skeinctl = inherited; };
      want = [ "skein-sim: direction" ];
    }
    {
      name = "an executable's dev-dependency on an executable";
      workspace = seededWith { manifests.skeinctl.dev-dependencies.skein-sim = inherited; };
      want = [ "skeinctl: direction" ];
    }
    {
      name = "a crate's dev-dependency on itself without test-util";
      workspace = seededWith { manifests.skein-runtime.dev-dependencies.skein-runtime = inherited; };
      want = [ "skein-runtime: direction" ];
    }
    {
      name = "a crate without a layer";
      workspace = seededWith { manifests.skein-bench.dependencies.skein-sim-model = inherited; };
      want = [ "skein-bench: no-layer" ];
    }
    {
      name = "a dependency on a crate without a layer";
      workspace = seededWithout "layers" [ "skein-runtime" ];
      want = [
        "skein-runtime: no-layer"
        "skein-sim-testbed: direction"
      ];
    }
    {
      name = "a layer-0 crate without a list";
      workspace = seededWithout "allowedDeps" [ "skein-proto" ];
      want = [ "skein-proto: no-list" ];
    }
    {
      name = "a layer-2 crate without a list";
      workspace = seededWithout "allowedDeps" [ "skein-runtime" ];
      want = [ "skein-runtime: no-list" ];
    }
    {
      name = "test-util in a normal dependency";
      workspace = seededWith { manifests.skein-sim.dependencies.skein-sim-model = testUtil; };
      want = [ "skein-sim: test-util-dependency" ];
    }
    {
      name = "test-util in a build-dependency";
      workspace = seededWith { manifests.skeinctl.build-dependencies.skein-proto = testUtil; };
      want = [ "skeinctl: test-util-dependency" ];
    }
    {
      name = "test-util in a target table's normal dependency";
      workspace = seededWith {
        manifests.skein-sim-testbed.target.${linux}.dependencies.skein-proto = testUtil;
      };
      want = [ "skein-sim-testbed: test-util-dependency" ];
    }
    {
      name = "test-util in the workspace's declaration, inherited by a normal dependency";
      workspace = seededWith { workspaceDependencies.tokio.features = [ "test-util" ]; };
      want = [ "skein-runtime: test-util-dependency" ];
    }
    {
      name = "test-util in a default feature";
      workspace = seededWith { manifests.skein-common.features.default = [ "test-util" ]; };
      want = [ "skein-common: test-util-feature" ];
    }
    {
      name = "a dependency's test-util in a default feature";
      workspace = seededWith {
        manifests.skein-sim-model.features.default = [ "skein-common/test-util" ];
      };
      want = [ "skein-sim-model: test-util-feature" ];
    }
    {
      name = "an optional dependency's test-util in another feature";
      workspace = seededWith {
        manifests.skein-sim-model.features.extra = [ "skein-common?/test-util" ];
      };
      want = [ "skein-sim-model: test-util-feature" ];
    }
  ];

  closures = [
    {
      crate = "skein-sim";
      want = [
        "skein-common"
        "skein-proto"
        "skein-runtime"
        "skein-sim"
        "skein-sim-model"
        "skein-sim-testbed"
      ];
    }
    {
      crate = "skeinctl";
      want = [
        "skein-common"
        "skein-proto"
        "skeinctl"
      ];
    }
    {
      crate = "skein-common";
      want = [ "skein-common" ];
    }
  ];

  failuresOf =
    workspace:
    crates.layerFailures workspace
    ++ crates.testUtilFailures { inherit (workspace) manifests workspaceDependencies; };
  results =
    map (
      c:
      let
        failures = failuresOf c.workspace;
        got = lib.sort lib.lessThan (map (failure: "${failure.crate}: ${failure.rule}") failures);
      in
      {
        inherit (c) name;
        ok = got == lib.sort lib.lessThan c.want;
        detail = "got ${builtins.toJSON got}, want ${builtins.toJSON c.want}";
        messages = map (failure: failure.message) failures;
      }
    ) cases
    ++ map (
      c:
      let
        got = crates.closure { inherit (seeded) manifests workspaceDependencies; } c.crate;
      in
      {
        name = "the closure of ${c.crate}";
        ok = got == c.want;
        detail = "got ${builtins.toJSON got}, want ${builtins.toJSON c.want}";
        messages = [ (toString got) ];
      }
    ) closures;

  report = lib.concatMapStrings (
    r:
    (if r.ok then "ok   ${r.name}\n" else "FAIL ${r.name}: ${r.detail}\n")
    + lib.concatMapStrings (message: "       ${message}\n") r.messages
  ) results;
  failed = builtins.any (r: !r.ok) results;
in
pkgs.runCommand "eval-crates"
  {
    inherit report;
    passAsFile = [ "report" ];
  }
  ''
    cat "$reportPath"
    ${lib.optionalString failed "exit 1"}
    touch $out
  ''
