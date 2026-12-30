# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Rules over the workspace's crates (ADR-176), pure functions of their manifests, so nix/rust.nix
# applies them to the workspace and nix/tests/eval-crates.nix to seeded ones. Every function takes
# - `manifests`: each crate's parsed Cargo.toml, keyed by its directory under crates/ (members =
#   ["crates/*"]);
# - `workspaceDependencies`: the root [workspace.dependencies], which a crate inherits with
#   `name.workspace = true`, its path and its features included.
# A rule returns its failures, each { crate, rule, message }: `rule` names what failed, `message`
# says it for a person, naming the crate and the dependency or feature.
{ lib }:
let
  # ADR-176 item 1. Layer N may depend on layers below N only.
  layer = {
    vocabulary = 0;
    pureLibraries = 1;
    adapters = 2;
    shellLibraries = 3;
    executables = 4;
  };

  kinds = {
    normal = "dependencies";
    dev = "dev-dependencies";
    build = "build-dependencies";
  };
  # What `cargo build -p NAME` compiles: no dev-dependency.
  builtKinds = [
    kinds.normal
    kinds.build
  ];
  allKinds = lib.attrValues kinds;

  testUtil = "test-util";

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
in
{
  inherit layer;

  # The dependency tables of the given kinds ("dependencies", "dev-dependencies",
  # "build-dependencies"), target-specific ones included.
  depTables = tableKinds: manifest: map (table: table.deps) (tablesOf tableKinds manifest);
  inherit isInherited;

  # checks.crate-layers (ADR-176 items 1–3). `layers` gives each crate its layer (`layer.*`),
  # `allowedDeps` each crate of layers 0–2 its dependency list (checks.crate-deps). Rules:
  # - no-layer: a crate has no layer;
  # - direction: a path dependency of any kind, target tables included, does not point to a crate of
  #   a lower layer: one of the same layer or above, an executable included, or one without a
  #   layer. A crate's dev-dependency on itself with `test-util` is allowed: its integration tests
  #   use the helpers that feature turns on;
  # - no-list: a crate of layers 0–2 has no dependency list.
  layerFailures =
    {
      manifests,
      workspaceDependencies,
      layers,
      allowedDeps,
    }:
    let
      crates = lib.attrNames manifests;
      layered = lib.filter (crate: layers ? ${crate}) crates;
      layerLabel = crate: if layers ? ${crate} then "layer ${toString layers.${crate}}" else "no layer";

      ownTestUtil =
        crate: dep: dep.kind == kinds.dev && dep.crate == crate && lib.elem testUtil dep.features;
      below = crate: dep: layers ? ${dep.crate} && layers.${dep.crate} < layers.${crate};
      upward =
        crate:
        map
          (
            dep:
            failure crate "direction"
              "crates/${crate} (${layerLabel crate}): [${dep.table}] ${dep.crate} (${layerLabel dep.crate}) is not in a lower layer"
          )
          (
            lib.filter (dep: !(below crate dep || ownTestUtil crate dep)) (
              pathDependenciesOf workspaceDependencies allKinds manifests.${crate}
            )
          );
    in
    map (crate: failure crate "no-layer" "crates/${crate}: no layer") (
      lib.filter (crate: !(layers ? ${crate})) crates
    )
    ++ lib.concatMap upward layered
    ++ map (
      crate: failure crate "no-list" "crates/${crate} (${layerLabel crate}): no dependency list"
    ) (lib.filter (crate: layers.${crate} <= layer.adapters && !(allowedDeps ? ${crate})) layered);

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
}
