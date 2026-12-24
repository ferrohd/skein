# ADR-128 `/etc/skein/profiles.json` is sealed: `/etc` is built only with the file made from the sealed data at its path

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-122 (its open consequence, #368) and ADR-085 item 4 (the guarantee now covers the
  file the runtime reads); 07 §4
- **Issue / PR:** #368

## Decision
Owner decision of 2026-12-24 (#368). `risk:high` (profile data).
1. **A second seal, on `environment.etc`.** `nix/modules/skein/profiles.nix` declares `environment.etc` again with
   only an `apply` (`sealFile`), which nixpkgs' declaration does not set. While `skein.enable` is set, the final value
   of `environment.etc`, which every builder of `/etc` reads, can be read only if:
   - the entry `skein/profiles.json` exists and is enabled;
   - its `target` is `skein/profiles.json` and its `mode` is `symlink`;
   - its `text` is `builtins.toJSON skein.profiles`, and its `source` is the store file nixpkgs' etc module makes from
     that text (`pkgs.writeText "etc-skein-profiles.json"`): the file built from the sealed data;
   - no other enabled entry reaches the path. Targets are resolved by component under the etc builder's output
     (empty and `.` components dropped, `..` going up but never above the root), and no other target may be the path,
     a directory above it or a path below it.

   Otherwise the read fails with ``Profile data is sealed (ADR-122, ADR-128): /etc/skein/profiles.json must be the
   file built from `skein.profiles' (<store path>), but <each fault>``. Nothing that reads `environment.etc`
   evaluates: `/etc` (built by the classic builder or as an overlay), the system, the Rust fixtures.
2. **Final values, not definitions.** The seal compares what the builders will use, whatever made it: `mkForce` or
   `mkOverride`, a plain definition, a second declaration of `environment.etc`, `environment.etc = lib.mkForce { … }`.
   A host that sets the same value (the shipped text again, with `mkForce`) still evaluates: the file is the same.
3. **Only while Skein is enabled.** With `skein.enable = false` the module writes no file and runs no A-check, and
   importing it changes nothing (ADR-085 item 7, `eval-disabled`). The seal then returns `environment.etc` as it is:
   with nothing of Skein's to protect, a file of the host's own at the path is the host's.
4. **Checks.** `eval-profiles-readonly` evaluates the reference node's `/etc` (`system.build.etc`) for every route
   listed under *Why*: each fails, and each evaluated before this ADR. The shipped `/etc`, the shipped text set again
   with `mkForce`, files beside the path (`skein/notes.txt`, `skein/profiles.json.bak`), a test that replaces the data
   module, and a node without Skein, with or without its own file at the path, evaluate. `eval-defaults` checks that
   the built reference node links `/etc/skein/profiles.json` to the entry's source.

## Why
- The runtime parses `/etc/skein/profiles.json` and nothing else (ADR-076 item 1), but the seal of ADR-122 and the
  A-checks see only `skein.profiles`. On `nixosConfigurations.sim-node` and the reference node (89ab144), these routes
  replaced or shadowed the file and evaluated, with no assertion failing:
  - `text` or `source` set with `mkForce` or `mkOverride 10`, or the whole entry replaced with `mkForce`;
  - a plain `text`: `types.lines` joins it to the shipped text, so the file is no longer JSON;
  - the entry disabled, leaving the path to a tmpfiles rule or an activation script, or copied (`mode = "0644"`) into
    the mutable `/etc`;
  - another entry at the path. The etc builder only logs "mismatched duplicate entry" (its `ret=1` is never returned)
    and keeps whichever entry comes first by name, so `aaa` with `target = "skein/profiles.json"` wins. The same
    holds with the entry moved away, or with the path spelled `./skein/profiles.json`, `x/../skein/profiles.json` or
    `../etc/skein/profiles.json`;
  - a directory (`environment.etc.skein.source`) or a glob (`"${dir}/*"`) at `skein`, which shadows the file; an
    entry below the path, which makes it a directory;
  - a second declaration of `environment.etc` whose submodule forces the text, or one with an `apply` of its own;
  - `environment.etc = lib.mkForce { … }`, with or without the entry.

  A tampered file can open the mesh (`crypto: false`) or lift an EIRP limit: values the A-checks refuse in
  `skein.profiles`.
- Comparing final values covers every route at once, including any not listed above. A check of definitions or
  priorities would have to know each route; `environment.etc` is defined by many nixpkgs modules and by hosts, on
  purpose.
- `pkgs.writeText` under the name nixpkgs gives the entry is the same derivation as the entry's `source`, so the
  comparison builds nothing, and the shipped systems keep their drvPaths. The text is compared as well, because the
  Rust fixtures (`nix/fixtures.nix`) read it.
- `apply` rather than an assertion, as in ADR-122: `assertions = lib.mkForce [ ]` would drop an assertion, and the
  fixtures read the entry without building the system. The module system refuses a second `apply` ("already
  declared"), so a host cannot add one of its own.
- Targets are compared by component because the classic builder makes each one a path under `$out/etc/`. A `..`
  above the output's root is held at the root, so the seal refuses such a target rather than miss one that comes
  back. A `..` that leaves `/etc` and stays out reaches nothing: the classic builder puts it outside `etc/`, and
  `mkcomposefs` refuses it for the overlay ("Invalid . or .. in path", verified 2026-12-24).
- The cost is small: the builders force every entry's `enable` and `target` anyway. Evaluating `sim-node`'s
  `toplevel` takes 0.05 % more thunks (4 210 538 → 4 212 481) and 0.09 % more function calls, within the noise of
  its CPU time (about 1.5 s).

## Rejected alternatives
- **An assertion that the entry's `source` is the built file** (the issue's first option): `assertions = lib.mkForce
  [ ]` drops it together with the A-checks, and the fixtures read the entry unchecked. Checking the entry alone also
  misses other entries at the path, a directory or glob above it, and a copy.
- **A store path given to the daemons** (a unit's `Environment`, a path in `defaults.toml`): moves the gap to the unit
  or to `defaults.toml`, which a host overrides the same way, while 07 §4 and ADR-076 name
  `/etc/skein/profiles.json`. No daemon unit exists yet to carry the path.
- **Embedding the data in the binaries at build time:** profile data in Rust, against 05 §1 (no regulatory value is
  hard-coded in a daemon) and ADR-076 (the data and its checks live in Nix; the runtime parses one file), and every
  data change would rebuild the crates.
- **A hash of the file, checked by the runtime:** the hash would come from the same build a host controls, and it adds
  a profile check outside Nix (ADR-076 item 1).
- **Accepting the gap and leaving it to review:** the routes are ordinary NixOS idioms, such as `mkForce` on a `text`,
  which review would have to spot in every host.

## Consequences
- `nix/modules/skein/profiles.nix`: `sealFile` and its `apply` on `environment.etc`; the entry's text is the same
  `builtins.toJSON skein.profiles`. `nix/tests/eval-profiles-readonly.nix`: each case reads the configuration it
  chooses, and the file's cases above. `nix/tests/eval-defaults.nix`: the link of the built file. 07 §4; ADR-122 and
  ADR-085 are marked.
- `profiles.json` is byte-identical, and the `toplevel` drvPaths of `sim-node`, `simhost` and the reference node are
  unchanged.
- No other module can declare an `apply` on `environment.etc` while Skein's module is imported: the module system
  refuses it. nixpkgs declares none.
- **Limits, left to review** (each an explicit edit, as in ADR-122):
  - `system.build.etc` (or the overlay's `system.build.etcMetadataImage` and `etcBasedir`) replaced with `mkForce`, or
    `system.systemBuilderCommands` changing the system's `etc`;
  - something that writes over the path on the node: a tmpfiles `L+` rule or an activation script while the entry
    stays, a unit's `BindReadOnlyPaths=` or `ExecStartPre=`;
  - a package override, or a nixpkgs overlay on `writeText` or `runCommandLocal`, which changes the entry's source and
    the seal's file alike;
  - a module that disables `profiles.nix`, which removes this seal with the data (ADR-122).
- The kernel has a gap of the same kind: a host can swap `boot.kernelPackages` past `checks.kernel-config` (#387).
