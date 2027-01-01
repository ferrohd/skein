# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Repository rules over the crates' manifests (crates.nix): each pure crate's and daemon core's dependency list
# (ADR-188, allowed-deps.nix) and its dependencies of test-util alone (test-util-only-deps.nix), test-util from
# dev-dependencies only (ADR-176 item 6), and the binaries that may hold skein-passphrase (ADR-190 item 9, ADR-198
# item 5, passphrase-binaries.nix).
{
  pkgs,
  lib,
  crates,
  manifests,
  workspaceDependencies,
  binaryNames,
  closure,
}:
let
  inherit (crates) depTables;
  allowedDeps = import ./allowed-deps.nix;
  testUtilOnlyDeps = import ./test-util-only-deps.nix;
  passphraseBinaries = import ./passphrase-binaries.nix;
  passphraseLinks = {
    inherit manifests workspaceDependencies;
    binaries = binaryNames;
    allowed = passphraseBinaries;
  };
  holdsPassphrase = lib.filter (crate: lib.elem crates.passphrase (closure crate)) binaryNames;

  directDeps =
    crate:
    lib.concatMap lib.attrNames (depTables [ "dependencies" "build-dependencies" ] manifests.${crate});
  extraDeps = lib.filterAttrs (_: extra: extra != [ ]) (
    lib.mapAttrs (
      crate: allowed: lib.subtractLists (allowed ++ testUtilOnlyDeps.${crate} or [ ]) (directDeps crate)
    ) allowedDeps
  );
  # What breaks test-util-only-deps.nix (crates.nix).
  testUtilOnlyFailures = crates.testUtilOnlyFailures { inherit manifests testUtilOnlyDeps; };

  # A check of rules over the manifests (crates.nix): its summary when none fails, else each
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
  crate-deps = pkgs.runCommand "crate-deps" { } (
    if extraDeps == { } && testUtilOnlyFailures == [ ] then
      lib.concatMapStrings (crate: ''
        echo ${lib.escapeShellArg "${crate}: ${toString (lib.length (directDeps crate))} dependencies, all on its list${lib.optionalString (testUtilOnlyDeps ? ${crate}) " or test-util's alone (${toString testUtilOnlyDeps.${crate}})"}"}
      '') (lib.attrNames allowedDeps)
      + ''
        touch $out
      ''
    else
      lib.concatMapStrings (crate: ''
        echo ${lib.escapeShellArg "crates/${crate}: not on its list in nix/pkgs/rust/allowed-deps.nix: ${toString extraDeps.${crate}}"} >&2
      '') (lib.attrNames extraDeps)
      + lib.concatMapStrings (failure: ''
        echo ${lib.escapeShellArg failure.message} >&2
      '') testUtilOnlyFailures
      + ''
        echo 'Each crate with a list depends only on what it allows (ADR-075, ADR-114): runtime code belongs in' >&2
        echo 'skein-runtime (its own list, ADR-206), the daemon crates or skein-sim. A crate that is needed joins' >&2
        echo 'the list in the same PR, with the ADR-081 vetting. A dependency of test-util alone' >&2
        echo '(test-util-only-deps.nix) is optional, turned on by test-util and by no other feature.' >&2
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
  passphrase-binaries = manifestCheck "passphrase-binaries" {
    failures = crates.passphraseFailures passphraseLinks;
    summary = [
      "${crates.passphrase} in ${toString holdsPassphrase}, all on the list;"
      "not in ${toString (lib.subtractLists holdsPassphrase binaryNames)}"
    ];
    rules = [
      "Only the binaries on the list in nix/pkgs/rust/passphrase-binaries.nix may contain skein-passphrase (ADR-190"
      "item 9, ADR-198 item 5): radiod and gossipd read the passphrase (ADR-076 item 3), the simulator and its static"
      "mesh provision and configure the sim nodes (ADR-100), the dashboard uses the validator, and each skein-api"
      "client, which joins the list in its PR, compiles the validator through skein-api (ADR-198 item 5). A binary that"
      "needs it joins the list in its PR, with its reason; any other reaches it by mistake, through the chain named"
      "above. The list names no crate that is no binary or holds no passphrase; a planned binary may be listed before"
      "it exists."
    ];
  };
}
