# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Rules over the workspace's crates (ADR-176, ADR-188, ADR-190), pure functions of their manifests,
# so nix/pkgs/rust applies them to the workspace and nix/tests/eval/crates.nix to seeded ones. The
# rules take
# - `manifests`: each crate's parsed Cargo.toml, keyed by its directory under crates/ (members =
#   ["crates/*"]);
# - `workspaceDependencies`: the root [workspace.dependencies], which a crate inherits with
#   `name.workspace = true`, its path and its features included.
# A rule returns its failures, each { crate, rule, message }: `rule` names what failed, `message`
# says it for a person, naming the crate and the dependency or feature.
{ lib }:
let
  # The dependency tables `cargo build -p NAME` compiles: no dev-dependency.
  builtKinds = [
    "dependencies"
    "build-dependencies"
  ];

  testUtil = "test-util";

  # The mesh passphrase's crate (ADR-190 item 4) and the daemons' API bodies (ADR-177), which compile
  # it through the validator (ADR-198 item 2).
  passphrase = "skein-passphrase";
  api = "skein-api";

  # A manifest's dependency tables of the given kinds, its own and those under
  # `[target.'cfg(…)'.*]`, each with its kind and its name as the manifest writes it.
  tablesOf =
    tableKinds: manifest:
    lib.concatMap (
      kind:
      lib.optional (manifest ? ${kind}) {
        inherit kind;
        name = kind;
        deps = manifest.${kind};
      }
      ++ lib.concatLists (
        lib.mapAttrsToList (
          target: tables:
          lib.optional (tables ? ${kind}) {
            inherit kind;
            name = "target.'${target}'.${kind}";
            deps = tables.${kind};
          }
        ) (manifest.target or { })
      )
    ) tableKinds;

  isInherited = spec: lib.isAttrs spec && (spec.workspace or false) == true;
  # `name = "1.0"` is `name = { version = "1.0" }`.
  asTable = spec: if lib.isAttrs spec then spec else { version = spec; };

  # Each dependency of the given kinds: its name, kind and table, the crate a path dependency points
  # to (null for any other) and its features, the workspace's and its own (Cargo adds them up).
  dependenciesOf =
    workspaceDependencies: tableKinds: manifest:
    lib.concatMap (
      table:
      lib.mapAttrsToList (
        name: spec:
        let
          own = asTable spec;
          inherited = lib.optionalAttrs (isInherited spec) (asTable (workspaceDependencies.${name} or { }));
          path = own.path or inherited.path or null;
        in
        {
          inherit name;
          inherit (table) kind;
          table = table.name;
          crate = if path == null then null else baseNameOf path;
          features = inherited.features or [ ] ++ own.features or [ ];
        }
      ) table.deps
    ) (tablesOf tableKinds manifest);

  pathDependenciesOf =
    workspaceDependencies: tableKinds: manifest:
    lib.filter (dep: dep.crate != null) (dependenciesOf workspaceDependencies tableKinds manifest);

  failure = crate: rule: message: { inherit crate rule message; };

  # The crates `cargo build -p CRATE` compiles of the workspace: CRATE and the crates its normal and
  # build path dependencies reach, target tables included (ADR-176 item 4). Sorted.
  closure =
    { manifests, workspaceDependencies }:
    crate:
    lib.sort lib.lessThan (
      map (entry: entry.key) (
        builtins.genericClosure {
          startSet = [ { key = crate; } ];
          operator =
            { key }:
            map (
              dep:
              if manifests ? ${dep.crate} then
                { key = dep.crate; }
              else
                throw "crates/${key}: [${dep.table}] ${dep.name} is a path dependency on no member of the workspace"
            ) (pathDependenciesOf workspaceDependencies builtKinds manifests.${key});
        }
      )
    );
in
{
  # The dependency tables of the given kinds ("dependencies", "dev-dependencies",
  # "build-dependencies"), target-specific ones included.
  depTables = tableKinds: manifest: map (table: table.deps) (tablesOf tableKinds manifest);

  # checks.test-util-dev-only (ADR-176 item 6): test helpers reach no binary, so only
  # dev-dependencies turn on a `test-util` feature. Rules:
  # - test-util-dependency: a normal or build dependency, target tables included, turns on its
  #   `test-util`, with its own features or the workspace's;
  # - test-util-feature: a feature other than `test-util` turns on `test-util`, the crate's own
  #   (`test-util`) or a dependency's (`dep/test-util`, `dep?/test-util`). The crate's `test-util`
  #   may turn on its dependencies' (`test-util = ["skein-common/test-util"]`).
  testUtilFailures =
    { manifests, workspaceDependencies }:
    let
      turnsOnTestUtil = feature: lib.last (lib.splitString "/" feature) == testUtil;
      inDependencies =
        crate: manifest:
        map
          (
            dep:
            failure crate "test-util-dependency"
              "crates/${crate}: [${dep.table}] ${dep.name} turns on ${testUtil}"
          )
          (
            lib.filter (dep: lib.elem testUtil dep.features) (
              dependenciesOf workspaceDependencies builtKinds manifest
            )
          );
      inFeatures =
        crate: manifest:
        lib.concatLists (
          lib.mapAttrsToList (
            feature: enables:
            map (
              enabled: failure crate "test-util-feature" "crates/${crate}: feature ${feature} turns on ${enabled}"
            ) (lib.filter turnsOnTestUtil enables)
          ) (removeAttrs (manifest.features or { }) [ testUtil ])
        );
    in
    lib.concatLists (
      lib.mapAttrsToList (
        crate: manifest: inDependencies crate manifest ++ inFeatures crate manifest
      ) manifests
    );

  # checks.crate-deps (#842): the dependencies a crate takes for its feature `test-util` alone
  # (test-util-only-deps.nix), which stay off its list (allowed-deps.nix), so a build without the
  # feature never compiles them. Takes, beside the manifests, `testUtilOnlyDeps`: crate → names.
  # Rules:
  # - test-util-only-not-optional: the name is in no dependency table, is a build dependency, or is
  #   a normal dependency that is not optional, in any table a target's included;
  # - test-util-only-not-turned-on: `test-util` does not list `dep:NAME`;
  # - test-util-only-other-feature: another feature turns it on (`dep:NAME`, `NAME/…`, `NAME?/…`).
  testUtilOnlyFailures =
    { manifests, testUtilOnlyDeps }:
    lib.concatLists (
      lib.mapAttrsToList (
        crate: names:
        let
          manifest = manifests.${crate};
          features = manifest.features or { };
          tables = tablesOf builtKinds manifest;
          entries =
            name:
            lib.concatMap (
              table:
              lib.optional (table.deps ? ${name}) {
                inherit (table) kind;
                table = table.name;
                spec = asTable table.deps.${name};
              }
            ) tables;
          notOptional =
            name:
            let
              found = entries name;
              misplaced = lib.filter (
                entry: entry.kind == "build-dependencies" || !(entry.spec.optional or false)
              ) found;
            in
            if found == [ ] then
              [
                (failure crate "test-util-only-not-optional" "crates/${crate}: ${name} is in no dependency table")
              ]
            else
              map (
                entry:
                failure crate "test-util-only-not-optional" (
                  if entry.kind == "build-dependencies" then
                    "crates/${crate}: [${entry.table}] ${name} is a build dependency"
                  else
                    "crates/${crate}: [${entry.table}] ${name} is not optional"
                )
              ) misplaced;
          turnsOn =
            name: enabled:
            enabled == "dep:${name}" || lib.hasPrefix "${name}/" enabled || lib.hasPrefix "${name}?/" enabled;
          notTurnedOn =
            name:
            lib.optional (!lib.elem "dep:${name}" (features.${testUtil} or [ ])) (
              failure crate "test-util-only-not-turned-on" "crates/${crate}: ${testUtil} does not turn on ${name}"
            );
          otherFeatures =
            name:
            map
              (
                feature:
                failure crate "test-util-only-other-feature"
                  "crates/${crate}: feature ${feature} turns on ${name}, which is ${testUtil}'s alone"
              )
              (
                lib.filter (feature: lib.any (turnsOn name) features.${feature}) (
                  lib.attrNames (removeAttrs features [ testUtil ])
                )
              );
        in
        lib.concatMap (name: notOptional name ++ notTurnedOn name ++ otherFeatures name) names
      ) testUtilOnlyDeps
    );

  inherit closure passphrase;

  # checks.passphrase-binaries (ADR-190 item 9 as amended by ADR-198 item 5): the passphrase's code
  # reaches only the binaries allowed to hold it. Takes, beside the manifests, `binaries` (the
  # crates Nix builds a binary of) and `allowed` (those that may contain skein-passphrase), both
  # from nix/pkgs/rust. Rules:
  # - passphrase-binary: a binary's closure (`closure`, its build dependencies' included) holds
  #   skein-passphrase and the binary is not allowed. The message gives one shortest chain of
  #   dependencies to it, and says so when the binary uses skein-api, each of whose clients joins
  #   the list in its own PR.
  # - passphrase-list: an allowed name is a crate of the workspace but no binary, or a binary whose
  #   closure holds no skein-passphrase, so the list says more than the binaries need (as
  #   cargo-deny's unmatched skips). A name with no crate yet, a planned binary, is allowed.
  passphraseFailures =
    {
      manifests,
      workspaceDependencies,
      binaries,
      allowed,
    }:
    let
      closureOf = closure { inherit manifests workspaceDependencies; };
      holds = crate: lib.elem passphrase (closureOf crate);
      depsOf =
        crate:
        lib.sort lib.lessThan (
          lib.unique (
            map (dep: dep.crate) (pathDependenciesOf workspaceDependencies builtKinds manifests.${crate})
          )
        );
      # One shortest chain from a crate that holds skein-passphrase to it; of equal ones, the first
      # by the dependencies' names.
      chain =
        crate:
        if crate == passphrase then
          [ crate ]
        else
          [ crate ]
          ++ lib.foldl' (
            shortest: next: if shortest == null || lib.length next < lib.length shortest then next else shortest
          ) null (map chain (lib.filter holds (depsOf crate)));
      how =
        crate:
        let
          steps = chain crate;
        in
        if lib.length steps == 2 then "directly" else lib.concatStringsSep " → " steps;
      unlisted =
        crate:
        failure crate "passphrase-binary" (
          "crates/${crate}: its binary contains ${passphrase} (${how crate}) and is not on the list"
          + lib.optionalString (lib.elem api (closureOf crate)) "; it uses ${api}: each ${api} client joins the list in its PR (ADR-198 item 5)"
        );
      overListed =
        name:
        failure name "passphrase-list" (
          if lib.elem name binaries then
            "${name} is on the list, but its binary holds no ${passphrase}"
          else
            "${name} is on the list, but crates/${name} is no binary"
        );
    in
    map unlisted (lib.filter (crate: holds crate && !lib.elem crate allowed) binaries)
    ++ map overListed (
      lib.filter (name: manifests ? ${name} && !(lib.elem name binaries && holds name)) allowed
    );
}
