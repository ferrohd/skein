# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S3.01e, ADR-176), a nix-unit suite (ADR-221 item 4): the rules of nix/pkgs/rust/crates.nix on a seeded
# workspace shaped like Skein's, two of its crates executables.
# - As seeded, it keeps every rule: its dev-dependencies turn on test-util, skein-sim-model's on
#   itself included, and skein-sim-model's test-util turns on skein-common's.
# - Each case changes it once and must fail exactly the rules it names, on the crates it names:
#   checks.test-util-dev-only (test-util-dependency, test-util-feature).
# - A binary's closure holds the crates its normal and build path dependencies reach, a target
#   table's included, and none of its dev-dependencies.
# - checks.passphrase-binaries (S3.16i, ADR-190, ADR-198) on a seeded workspace of the split's crates
#   and five binaries: as seeded, skein-passphrase reaches only listed binaries; each case changes it
#   once and must fail with exactly the binaries it names, each with its shortest chain to the
#   passphrase (passphrase-binary), or the list's entries that no binary needs (passphrase-list).
# - checks.crate-deps' dependencies of test-util alone (#842) on the seeded workspace, whose
#   skein-common takes tracing for test-util: as seeded none fails; each case changes it once and
#   must fail exactly the rules it names (test-util-only-not-optional, -not-turned-on,
#   -other-feature).
{ lib }:
let
  crates = import ../../pkgs/rust/crates.nix { inherit lib; };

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
        tracing = "0.1";
        prost-build = "0.14";
        tokio = {
          version = "1";
          default-features = false;
        };
      };
    manifests = {
      skein-common = {
        dependencies = {
          serde = inherited;
          tracing = inherited // {
            optional = true;
          };
        };
        features.test-util = [ "dep:tracing" ];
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
  };
  seededWith = lib.recursiveUpdate seeded;

  # skein-common's dependency of test-util alone, as nix/pkgs/rust/test-util-only-deps.nix lists them.
  testUtilOnlyDeps.skein-common = [ "tracing" ];
  testUtilOnlyCases = [
    {
      name = "as seeded: tracing optional, turned on by test-util alone";
      workspace = seeded;
      want = [ ];
    }
    {
      name = "a dependency of test-util alone that is not optional";
      workspace = seededWith { manifests.skein-common.dependencies.tracing.optional = false; };
      want = [ "skein-common: test-util-only-not-optional" ];
    }
    {
      name = "a dependency of test-util alone, not optional in a target table";
      workspace = seededWith { manifests.skein-common.target.${linux}.dependencies.tracing = inherited; };
      want = [ "skein-common: test-util-only-not-optional" ];
    }
    {
      name = "a dependency of test-util alone that is a build dependency too";
      workspace = seededWith { manifests.skein-common.build-dependencies.tracing = inherited; };
      want = [ "skein-common: test-util-only-not-optional" ];
    }
    {
      name = "a dependency of test-util alone in no table";
      workspace = seeded // {
        manifests = seeded.manifests // {
          skein-common = {
            dependencies.serde = inherited;
            features.test-util = [ "dep:tracing" ];
          };
        };
      };
      want = [ "skein-common: test-util-only-not-optional" ];
    }
    {
      name = "a dependency of test-util alone that test-util does not list";
      workspace = seededWith { manifests.skein-common.features.test-util = [ ]; };
      want = [ "skein-common: test-util-only-not-turned-on" ];
    }
    {
      name = "a dependency of test-util alone that another feature turns on (dep:)";
      workspace = seededWith { manifests.skein-common.features.extra = [ "dep:tracing" ]; };
      want = [ "skein-common: test-util-only-other-feature" ];
    }
    {
      name = "a dependency of test-util alone whose feature another feature turns on";
      workspace = seededWith { manifests.skein-common.features.extra = [ "tracing/std" ]; };
      want = [ "skein-common: test-util-only-other-feature" ];
    }
    {
      name = "a dependency of test-util alone whose feature another feature turns on if on";
      workspace = seededWith { manifests.skein-common.features.extra = [ "tracing?/std" ]; };
      want = [ "skein-common: test-util-only-other-feature" ];
    }
  ];

  cases = [
    {
      name = "as seeded: test-util from dev-dependencies, skein-sim-model's on itself, and from skein-sim-model's test-util";
      workspace = seeded;
      want = [ ];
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

  # The split's crates (ADR-190) and five binaries. radiod, the dashboard and the simulator hold
  # skein-passphrase and are listed, as is gossipd, which is no binary yet; linkd uses the validator
  # in its tests only, and skeinctl only skein-common.
  seededLinks = {
    workspaceDependencies =
      lib.genAttrs
        [
          "skein-common"
          "skein-passphrase"
          "skein-config"
          "skein-api"
          "skein-radio-core"
          "skein-radiod"
          "skein-dashboard"
          "skein-sim"
          "skein-linkd"
          "skeinctl"
        ]
        (crate: {
          path = "crates/${crate}";
        });
    manifests = {
      skein-common = { };
      skein-passphrase = { };
      skein-config.dependencies = {
        skein-common = inherited;
        skein-passphrase = inherited;
      };
      skein-api.dependencies = {
        skein-common = inherited;
        skein-config = inherited;
      };
      skein-radio-core.dependencies.skein-config = inherited;
      skein-radiod.dependencies = {
        skein-radio-core = inherited;
        skein-api = inherited;
      };
      skein-dashboard.dependencies.skein-api = inherited;
      skein-sim.dependencies = {
        skein-config = inherited;
        skein-passphrase = inherited;
      };
      skein-linkd = {
        dependencies.skein-common = inherited;
        dev-dependencies.skein-config = testUtil;
      };
      skeinctl.dependencies.skein-common = inherited;
    };
    binaries = [
      "skein-radiod"
      "skein-dashboard"
      "skein-sim"
      "skein-linkd"
      "skeinctl"
    ];
    allowed = [
      "skein-radiod"
      "skein-gossipd"
      "skein-sim"
      "skein-dashboard"
    ];
  };
  withLinks = lib.recursiveUpdate seededLinks;
  notListed =
    crate: how:
    "passphrase-binary: crates/${crate}: its binary contains skein-passphrase (${how}) and is not on the list";
  apiClient =
    message:
    "${message}; it uses skein-api: each skein-api client joins the list in its PR (ADR-198 item 5)";
  overListed = name: why: "passphrase-list: ${name} is on the list, but ${why}";

  linkCases = [
    {
      name = "as seeded: the passphrase only in listed binaries, linkd's tests aside, gossipd planned";
      workspace = seededLinks;
      want = [ ];
    }
    {
      name = "skein-api in a binary not on the list";
      workspace = withLinks { manifests.skeinctl.dependencies.skein-api = inherited; };
      want = [
        (apiClient (notListed "skeinctl" "skeinctl → skein-api → skein-config → skein-passphrase"))
      ];
    }
    {
      name = "the validator in a binary not on the list";
      workspace = withLinks { manifests.skein-linkd.dependencies.skein-config = inherited; };
      want = [ (notListed "skein-linkd" "skein-linkd → skein-config → skein-passphrase") ];
    }
    {
      name = "the validator as an optional dependency";
      workspace = withLinks {
        manifests.skein-linkd.dependencies.skein-config = inherited // {
          optional = true;
        };
      };
      want = [ (notListed "skein-linkd" "skein-linkd → skein-config → skein-passphrase") ];
    }
    {
      name = "skein-passphrase itself, in a target table";
      workspace = withLinks {
        manifests.skein-linkd.target.${linux}.dependencies.skein-passphrase = inherited;
      };
      want = [ (notListed "skein-linkd" "directly") ];
    }
    {
      name = "skein-passphrase renamed in the crate";
      workspace = withLinks {
        manifests.skein-linkd.dependencies.secret = {
          path = "../skein-passphrase";
          package = "skein-passphrase";
        };
      };
      want = [ (notListed "skein-linkd" "directly") ];
    }
    {
      name = "skein-passphrase renamed in the workspace's declaration";
      workspace = withLinks {
        workspaceDependencies.secret = {
          path = "crates/skein-passphrase";
          package = "skein-passphrase";
        };
        manifests.skein-linkd.dependencies.secret = inherited;
      };
      want = [ (notListed "skein-linkd" "directly") ];
    }
    {
      name = "the validator in a build-dependency";
      workspace = withLinks { manifests.skeinctl.build-dependencies.skein-config = inherited; };
      want = [ (notListed "skeinctl" "skeinctl → skein-config → skein-passphrase") ];
    }
    {
      name = "skein-common holding the passphrase, as before the validator left it";
      workspace = withLinks { manifests.skein-common.dependencies.skein-passphrase = inherited; };
      want = [
        (notListed "skein-linkd" "skein-linkd → skein-common → skein-passphrase")
        (notListed "skeinctl" "skeinctl → skein-common → skein-passphrase")
      ];
    }
    {
      name = "the simulator taken off the list: it holds the passphrase directly";
      workspace = withLinks {
        allowed = [
          "skein-radiod"
          "skein-dashboard"
        ];
      };
      want = [ (notListed "skein-sim" "directly") ];
    }
    {
      name = "radiod taken off the list: an API client, the first of two shortest chains";
      workspace = withLinks {
        allowed = [
          "skein-sim"
          "skein-dashboard"
        ];
      };
      want = [
        (apiClient (notListed "skein-radiod" "skein-radiod → skein-api → skein-config → skein-passphrase"))
      ];
    }
    {
      name = "a library on the list";
      workspace = withLinks { allowed = seededLinks.allowed ++ [ "skein-config" ]; };
      want = [ (overListed "skein-config" "crates/skein-config is no binary") ];
    }
    {
      name = "a binary on the list that holds no passphrase";
      workspace = withLinks { allowed = seededLinks.allowed ++ [ "skeinctl" ]; };
      want = [ (overListed "skeinctl" "its binary holds no skein-passphrase") ];
    }
  ];

  failuresOf =
    workspace: crates.testUtilFailures { inherit (workspace) manifests workspaceDependencies; };
  sorted = lib.sort lib.lessThan;
in
import ./lib/suite.nix { inherit lib; } (
  map (c: {
    inherit (c) name;
    expr = sorted (map (failure: "${failure.crate}: ${failure.rule}") (failuresOf c.workspace));
    expected = sorted c.want;
  }) cases
  ++ map (c: {
    inherit (c) name;
    expr = sorted (
      map (failure: "${failure.crate}: ${failure.rule}") (
        crates.testUtilOnlyFailures {
          inherit (c.workspace) manifests;
          inherit testUtilOnlyDeps;
        }
      )
    );
    expected = sorted c.want;
  }) testUtilOnlyCases
  ++ map (c: {
    name = "the closure of ${c.crate}";
    expr = crates.closure { inherit (seeded) manifests workspaceDependencies; } c.crate;
    expected = c.want;
  }) closures
  ++ map (c: {
    inherit (c) name;
    expr = sorted (
      map (failure: "${failure.rule}: ${failure.message}") (crates.passphraseFailures c.workspace)
    );
    expected = sorted c.want;
  }) linkCases
)
