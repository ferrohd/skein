# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Rules over the workspace's crates (ADR-175, ADR-176, ADR-188), pure functions of their manifests or
# sources, so nix/rust.nix applies them to the workspace and nix/tests/eval-crates.nix to seeded ones.
# The rules over manifests take
# - `manifests`: each crate's parsed Cargo.toml, keyed by its directory under crates/ (members =
#   ["crates/*"]);
# - `workspaceDependencies`: the root [workspace.dependencies], which a crate inherits with
#   `name.workspace = true`, its path and its features included.
# The rules over sources take
# - `sources`: each crate's `src/` as a tree, keyed as `manifests`: a Rust file's text under its
#   name, a directory's tree under its name;
# - `testOnlyDirs`, `testOnlyFiles`: the names of test code, which the binaries' sources leave out
#   (nix/rust.nix).
# A rule returns its failures, each { crate, rule, message }: `rule` names what failed, `message`
# says it for a person, naming the crate and the dependency, feature or file.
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

  # A daemon's core, `skein-<name>-core` (ADR-175 item 1).
  isCore = crate: builtins.match "skein-.+-core" crate != null;

  # std's modules through which code reaches the system (ADR-175 item 2): files, sockets, threads,
  # processes, the environment, and the platforms' own (Unix sockets, file descriptors).
  systemModules = [
    "fs"
    "net"
    "thread"
    "process"
    "env"
    "os"
  ];
  systemModule = "(${lib.concatStringsSep "|" systemModules})";
  # A character no identifier has, around a name: `std::fs` matches, `std::fsx` and `xstd::fs` do not.
  boundary = "[^A-Za-z0-9_]";

  # The first group of each match of `regex` in `text`.
  firstGroups = regex: text: map lib.head (lib.filter lib.isList (builtins.split regex text));

  # What names nothing in Rust: a line comment, a block comment (not nested), a string literal
  # (byte and C strings' too) and a character literal. A raw string with a quote or a final
  # backslash in it (`r#"a"b"#`, `r"C:\"`) is misread, and so is what follows it up to the next quote.
  literal = lib.concatStringsSep "|" [
    "//[^\n]*"
    "/[*]([^*]|[*]+[^*/])*[*]+/"
    "\"([^\"\\\\]|\\\\.)*\""
    "'([^'\\\\]|\\\\.)'"
  ];

  # The system modules a Rust text names: in a path (`std::fs::read`, `use ::std::net::UdpSocket`)
  # or at the top of a `use std::{…}` group (`use std::{fs, io::Write}`), one nested group deep.
  # Comments and literals are left out, each a space, so prose and strings may name them; a newline
  # at either end gives a name there its boundary.
  systemModulesIn =
    text:
    let
      code = lib.concatMapStrings (part: if lib.isString part then part else " ") (
        builtins.split literal "\n${text}\n"
      );
      inPaths = firstGroups "${boundary}std::${systemModule}${boundary}" code;
      groups = firstGroups "${boundary}std::[{]([^{}]*([{][^{}]*[}][^{}]*)*)[}]" code;
      # A group without the groups nested in it: `io::{self, Write}` is `io::`.
      outer = group: lib.concatStrings (lib.filter lib.isString (builtins.split "[{][^{}]*[}]" group));
      inGroups = lib.concatMap (
        group: firstGroups "[{,[:space:]]${systemModule}${boundary}" "{${outer group}}"
      ) groups;
    in
    lib.unique (inPaths ++ inGroups);

  # A core's production files under its `src/`, each { crate, path, text }: test code is left out
  # by the names the binaries' sources leave it out by.
  coreFiles =
    {
      sources,
      testOnlyDirs,
      testOnlyFiles,
    }:
    let
      filesOf =
        crate: dir: tree:
        lib.concatLists (
          lib.mapAttrsToList (
            name: node:
            if lib.isAttrs node then
              lib.optionals (!lib.elem name testOnlyDirs) (filesOf crate "${dir}/${name}" node)
            else
              lib.optional (!lib.elem name testOnlyFiles) {
                inherit crate;
                path = "${dir}/${name}";
                text = node;
              }
          ) tree
        );
    in
    lib.concatLists (
      lib.mapAttrsToList (crate: filesOf crate "crates/${crate}/src") (
        lib.filterAttrs (crate: _: isCore crate) sources
      )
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
in
{
  # The dependency tables of the given kinds ("dependencies", "dev-dependencies",
  # "build-dependencies"), target-specific ones included.
  depTables = tableKinds: manifest: map (table: table.deps) (tablesOf tableKinds manifest);
  inherit isInherited;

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

  inherit systemModules coreFiles;

  # checks.core-purity (ADR-175 item 2): a daemon's core opens no file or socket, starts no thread
  # or process and reads no environment variable; its shell does, and passes in what it got. Rule:
  # - core-std-module: a production file of a core (`coreFiles`) names std's `fs`, `net`, `thread`,
  #   `process`, `env` or `os` (`systemModulesIn`). Addresses are `core::net`'s types.
  corePurityFailures =
    args:
    lib.concatMap (
      file:
      map (module: failure file.crate "core-std-module" "${file.path} names std::${module}") (
        systemModulesIn file.text
      )
    ) (coreFiles args);

  inherit closure passphrase;

  # checks.passphrase-binaries (ADR-190 item 9 as amended by ADR-198 item 5): the passphrase's code
  # reaches only the binaries allowed to hold it. Takes, beside the manifests, `binaries` (the
  # crates Nix builds a binary of) and `allowed` (those that may contain skein-passphrase), both
  # from nix/rust.nix. Rules:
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
