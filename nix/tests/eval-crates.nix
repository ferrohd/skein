# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S3.01e, ADR-176): the rules of nix/lib/crates.nix on a seeded workspace shaped like
# Skein's, two of its crates executables.
# - As seeded, it keeps every rule: its dev-dependencies turn on test-util, skein-sim-model's on
#   itself included, and skein-sim-model's test-util turns on skein-common's.
# - Each case changes it once and must fail exactly the rules it names, on the crates it names:
#   checks.test-util-dev-only (test-util-dependency, test-util-feature).
# - A binary's closure holds the crates its normal and build path dependencies reach, a target
#   table's included, and none of its dev-dependencies.
# - checks.core-purity (S3.01t, ADR-175) on seeded sources of two cores and a shell: as seeded, only
#   test code, the shell, comments and literals name std's system modules; each case changes one
#   core's file once and must fail with exactly the files and modules it names (core-std-module).
#   The production files are the cores' without their test code.
# - checks.test-code-placement (S3.02q, ADR-176) on seeded sources of two crates: as seeded, test-gated
#   code sits only in test code, in comments and literals, or on the declarations of test modules;
#   each case changes one production file once and must fail with exactly the items it names, at
#   their lines (test-gated-item).
# - checks.passphrase-binaries (S3.16i, ADR-190, ADR-198) on a seeded workspace of the split's crates
#   and five binaries: as seeded, skein-passphrase reaches only listed binaries; each case changes it
#   once and must fail with exactly the binaries it names, each with its shortest chain to the
#   passphrase (passphrase-binary), or the list's entries that no binary needs (passphrase-list).
{ pkgs, lib }:
let
  crates = import ../lib/crates.nix { inherit lib; };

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
  };
  seededWith = lib.recursiveUpdate seeded;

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

  # Two cores and a shell. The cores' test code (`tests.rs`, `testing.rs`, `fakes/`) names std's
  # system modules, as tests may; their production code names std's others, `core::net`'s
  # addresses, a lookalike (`std::thread_local!`) and, in comments and literals only, the system
  # modules.
  seededSources = {
    sources = {
      skein-radio-core = {
        "lib.rs" = ''
          //! Decisions only: no std::fs, std::net or std::thread here.
          /* Nor std::os, in a block
             comment. */
          const HELP: &str = "file://std::env, \"std::process\"";
          const QUOTE: char = '"';
          use core::net::Ipv4Addr;
          use std::collections::BTreeMap;
          use std::{fmt, io::{self, Write}};
          mod plan;
          #[cfg(test)]
          mod tests;
        '';
        "tests.rs" = "use std::fs;\n";
        "testing.rs" = "use std::{env, thread};\n";
        plan = {
          "reason.rs" = "pub(crate) struct Reason; // a reason, not std::process\n";
          "tests.rs" = "fn spawned() { std::process::Command::new(\"iw\"); }\n";
        };
        fakes."net.rs" = "use std::net::UdpSocket;\n";
      };
      skein-gossip-core."lib.rs" = ''
        use std::time::Duration;
        std::thread_local! { static SEEN: u8 = 0; }
      '';
      skein-radiod."main.rs" = ''
        use std::fs;
        use std::net::UdpSocket;
        fn main() { std::thread::spawn(|| ()); }
      '';
    };
    testOnlyDirs = [ "fakes" ];
    testOnlyFiles = [
      "tests.rs"
      "testing.rs"
    ];
  };
  withSources = lib.recursiveUpdate seededSources;

  # A library and a shell whose production files hold test-gated code only where they may.
  seededPlacement = {
    sources = {
      skein-sim-model = {
        "lib.rs" = ''
          //! A doc that writes #[cfg(test)] fn helper() {} in prose.
          #![cfg_attr(not(test), warn(clippy::indexing_slicing))]
          /* A block comment over lines,
             #[cfg(test)] in it. */
          const HELP: &str = "#[cfg(test)] mod x;";
          #[cfg(feature = "plots")]
          pub mod plot;
          pub mod scenario;
          #[cfg(any(
              test,
              feature = "test-util"
          ))]
          pub mod testing;
          #[cfg(test)]
          mod tests;
        '';
        "tests.rs" = "#[cfg(test)]\nfn helper() {}\n";
        "testing.rs" = "#[cfg(test)]\nimpl Scenario { fn fake() {} }\n";
        scenario = {
          "load.rs" = ''
            pub struct Scenario;
            impl Scenario {
                pub fn load() -> Self {
                    Self
                }
            }
            #[cfg(any(test, feature = "test-util"))]
            mod testing;
            #[cfg(test)]
            mod tests;
          '';
          "testing.rs" = "#[cfg(any(test, feature = \"test-util\"))]\npub fn from_text() {}\n";
        };
      };
      skein-sim = {
        "main.rs" = ''
          mod testbed;
          fn main() {}
          #[cfg(test)]
          mod tests;
        '';
        testbed = {
          "mod.rs" = ''
            mod plan;
            #[cfg(test)]
            pub(crate) mod fakes;
          '';
          "plan.rs" = ''
            pub(crate) struct Plan;
            #[cfg(test)]
            pub(in crate::testbed) mod testing;
          '';
          fakes."net.rs" = "#[cfg(test)]\npub(crate) fn fake() {}\n";
        };
      };
    };
    testOnlyDirs = [
      "tests"
      "fakes"
      "snapshots"
      "proptest-regressions"
    ];
    testOnlyFiles = [
      "tests.rs"
      "testing.rs"
    ];
  };
  withPlacement = lib.recursiveUpdate seededPlacement;
  plan = text: withPlacement { sources.skein-sim.testbed."plan.rs" = text; };
  planLine =
    line: item: "test-gated-item: crates/skein-sim/src/testbed/plan.rs:${toString line}: ${item}";
  planTest =
    line: item: "test-attribute: crates/skein-sim/src/testbed/plan.rs:${toString line}: ${item}";

  placementCases = [
    {
      name = "as seeded: test-gated code in test code, comments and literals, and on test modules";
      sources = seededPlacement;
      want = [ ];
    }
    {
      name = "an inline test module";
      sources = plan "pub(crate) struct Plan;\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n";
      want = [ (planLine 2 "#[cfg(test)] on `mod tests {`") ];
    }
    {
      name = "a test helper in an impl, under a doc and an attribute";
      sources = plan ''
        pub(crate) struct Plan;
        impl Plan {
            /// For the tests.
            #[cfg(test)]
            #[must_use]
            pub(crate) fn fake() -> Self {
                Self
            }
        }
      '';
      want = [ (planLine 4 "#[cfg(test)] on `pub(crate) fn fake() -> Self {`") ];
    }
    {
      name = "a test-util helper, its cfg over lines";
      sources = withPlacement {
        sources.skein-sim-model.scenario."load.rs" = ''
          pub struct Scenario;
          impl Scenario {
              #[cfg(any(
                  test,
                  feature = "test-util"
              ))]
              pub fn from_text() -> Self {
                  Self
              }
          }
        '';
      };
      want = [
        "test-gated-item: crates/skein-sim-model/src/scenario/load.rs:3: #[cfg(any(test,feature=\"test-util\"))] on `pub fn from_text() -> Self {`"
      ];
    }
    {
      name = "a re-export for the tests";
      sources = plan "pub(crate) struct Plan;\n#[cfg(test)]\npub(crate) use self::testing::fake;\n";
      want = [ (planLine 2 "#[cfg(test)] on `pub(crate) use self::testing::fake;`") ];
    }
    {
      name = "a derive only tests use";
      sources = plan "#[derive(Debug)]\n#[cfg_attr(test, derive(Clone, PartialEq))]\npub(crate) struct Plan;\n";
      want = [ (planLine 2 "#[cfg_attr(test,derive(Clone,PartialEq))] on `pub(crate) struct Plan;`") ];
    }
    {
      name = "cfg!(test) in an expression";
      sources = plan "pub(crate) struct Plan;\nfn quick() -> bool {\n    cfg!(test)\n}\n";
      want = [ (planLine 3 "cfg!(test)") ];
    }
    {
      name = "test in all(), with another predicate, its string blanked";
      sources = plan "#[cfg(all(test, target_os = \"linux\"))]\nfn on_linux() {}\n";
      want = [ (planLine 1 "#[cfg(all(test,target_os=\"\"))] on `fn on_linux() {}`") ];
    }
    {
      name = "the test-util feature alone";
      sources = plan "#[cfg(feature = \"test-util\")]\npub(crate) mod testing;\n";
      want = [ (planLine 1 "#[cfg(feature=\"test-util\")] on `pub(crate) mod testing;`") ];
    }
    {
      name = "a test-gated module that is no test code's";
      sources = plan "#[cfg(test)]\nmod helpers;\n";
      want = [ (planLine 1 "#[cfg(test)] on `mod helpers;`") ];
    }
    {
      name = "a test module at another path";
      sources = plan "#[cfg(test)]\n#[path = \"plan_tests.rs\"]\nmod tests;\n";
      want = [ (planLine 1 "#[cfg(test)] on `mod tests;`") ];
    }
    {
      name = "a production file gated as test code, after a block comment over lines";
      sources = plan "/* Lines\n   of a comment. */\n#![cfg(test)]\nfn helper() {}\n";
      want = [ (planLine 3 "#![cfg(test)] on `fn helper() {}`") ];
    }
    {
      name = "two items in one file";
      sources = plan ''
        #[cfg(test)]
        const FAKE: u8 = 0;
        fn real() {}
        #[cfg(test)]
        fn fake() {}
      '';
      want = [
        (planLine 1 "#[cfg(test)] on `const FAKE: u8 = 0;`")
        (planLine 4 "#[cfg(test)] on `fn fake() {}`")
      ];
    }
    {
      name = "a helper production builds and tests do without";
      sources = plan ''
        #[cfg_attr(not(test), expect(dead_code, reason = "a test's"))]
        fn helper() {}
      '';
      want = [
        (planLine 1 "#[cfg_attr(not(test),expect(dead_code,reason=\"\"))] on `fn helper() {}`")
      ];
    }
    {
      name = "cfg(doctest), as cfg(test)";
      sources = plan "#[cfg(doctest)]\npub(crate) struct Example;\n";
      want = [ (planLine 1 "#[cfg(doctest)] on `pub(crate) struct Example;`") ];
    }
    {
      name = "a test function, bare";
      sources = plan "pub(crate) struct Plan;\n#[test]\nfn plans() {}\n";
      want = [ (planTest 2 "#[test] on `fn plans() {}`") ];
    }
    {
      name = "tokio's test with its arguments, rstest's and an expected panic";
      sources = plan ''
        #[tokio::test(start_paused = true)]
        async fn waits() {}
        #[rstest]
        #[should_panic(expected = "a plan")]
        fn panics() {}
      '';
      want = [
        (planTest 1 "#[tokio::test(start_paused=true)] on `async fn waits() {}`")
        (planTest 3 "#[rstest] on `fn panics() {}`")
        (planTest 4 "#[should_panic(expected=\"\")] on `fn panics() {}`")
      ];
    }
  ];

  purityCases = [
    {
      name = "as seeded: std's system modules only in test code, the shell, comments and literals";
      sources = seededSources;
      want = [ ];
    }
    {
      name = "a use of std::fs";
      sources = withSources { sources.skein-radio-core.plan."reason.rs" = "use std::fs;\n"; };
      want = [ "crates/skein-radio-core/src/plan/reason.rs names std::fs" ];
    }
    {
      name = "std::net in an expression's path";
      sources = withSources {
        sources.skein-gossip-core."lib.rs" = "fn bind() { std::net::UdpSocket::bind(\"0.0.0.0:0\"); }\n";
      };
      want = [ "crates/skein-gossip-core/src/lib.rs names std::net" ];
    }
    {
      name = "std::thread from the root, ::std";
      sources = withSources {
        sources.skein-gossip-core."lib.rs" = "fn f() { ::std::thread::spawn(|| ()); }";
      };
      want = [ "crates/skein-gossip-core/src/lib.rs names std::thread" ];
    }
    {
      name = "std::env in a use group";
      sources = withSources {
        sources.skein-radio-core."lib.rs" = "use std::{collections::BTreeMap, env};\n";
      };
      want = [ "crates/skein-radio-core/src/lib.rs names std::env" ];
    }
    {
      name = "std::process beside a nested group, over lines";
      sources = withSources {
        sources.skein-radio-core."lib.rs" = ''
          use std::{
              io::{self, Read},
              process::Command,
          };
        '';
      };
      want = [ "crates/skein-radio-core/src/lib.rs names std::process" ];
    }
    {
      name = "three modules in one file";
      sources = withSources {
        sources.skein-radio-core.plan."reason.rs" = ''
          use std::{fs, net::TcpStream};
          fn args() { std::env::args(); }
        '';
      };
      want = [
        "crates/skein-radio-core/src/plan/reason.rs names std::env"
        "crates/skein-radio-core/src/plan/reason.rs names std::fs"
        "crates/skein-radio-core/src/plan/reason.rs names std::net"
      ];
    }
    {
      name = "std::fs after a string with // in it";
      sources = withSources {
        sources.skein-radio-core.plan."reason.rs" =
          "fn f() { let _ = \"http://x\"; std::fs::read(\"y\"); }\n";
      };
      want = [ "crates/skein-radio-core/src/plan/reason.rs names std::fs" ];
    }
    {
      name = "std::env after a character literal of a quote";
      sources = withSources {
        sources.skein-radio-core.plan."reason.rs" =
          "fn f() { let _ = '\"'; std::env::args(); let _ = \"x\"; }\n";
      };
      want = [ "crates/skein-radio-core/src/plan/reason.rs names std::env" ];
    }
    {
      name = "std::thread after a block comment naming std::net";
      sources = withSources {
        sources.skein-gossip-core."lib.rs" = "/* std::net */ fn f() { std::thread::spawn(|| ()); }\n";
      };
      want = [ "crates/skein-gossip-core/src/lib.rs names std::thread" ];
    }
    {
      name = "a Unix socket, std::os";
      sources = withSources {
        sources.skein-gossip-core."lib.rs" = "use std::os::unix::net::UnixDatagram;\n";
      };
      want = [ "crates/skein-gossip-core/src/lib.rs names std::os" ];
    }
    {
      name = "a core found by its name";
      sources = withSources { sources.skein-link-core."lib.rs" = "use std::process;\n"; };
      want = [ "crates/skein-link-core/src/lib.rs names std::process" ];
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
    ) closures
    ++ map (
      c:
      let
        failures = crates.corePurityFailures c.sources;
        got = lib.sort lib.lessThan (map (failure: failure.message) failures);
      in
      {
        inherit (c) name;
        ok = got == c.want && lib.all (failure: failure.rule == "core-std-module") failures;
        detail = "got ${builtins.toJSON got}, want ${builtins.toJSON c.want}";
        messages = got;
      }
    ) purityCases
    ++ map (
      c:
      let
        failures = crates.testPlacementFailures c.sources;
        got = lib.sort lib.lessThan (map (failure: "${failure.rule}: ${failure.message}") failures);
      in
      {
        inherit (c) name;
        ok = got == lib.sort lib.lessThan c.want;
        detail = "got ${builtins.toJSON got}, want ${builtins.toJSON c.want}";
        messages = got;
      }
    ) placementCases
    ++ map (
      c:
      let
        failures = crates.passphraseFailures c.workspace;
        got = lib.sort lib.lessThan (map (failure: "${failure.rule}: ${failure.message}") failures);
      in
      {
        inherit (c) name;
        ok = got == lib.sort lib.lessThan c.want;
        detail = "got ${builtins.toJSON got}, want ${builtins.toJSON c.want}";
        messages = got;
      }
    ) linkCases
    ++ [
      (
        let
          got = lib.sort lib.lessThan (map (file: file.path) (crates.coreFiles seededSources));
          want = [
            "crates/skein-gossip-core/src/lib.rs"
            "crates/skein-radio-core/src/lib.rs"
            "crates/skein-radio-core/src/plan/reason.rs"
          ];
        in
        {
          name = "the production files of the cores";
          ok = got == want;
          detail = "got ${builtins.toJSON got}, want ${builtins.toJSON want}";
          messages = [ (toString got) ];
        }
      )
    ];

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
