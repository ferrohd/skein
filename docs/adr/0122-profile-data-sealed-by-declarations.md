# ADR-122 Profile data is sealed: `profiles.nix` alone declares its options, and only it or a test defines them **[Amended by ADR-128: its open consequence, `/etc/skein/profiles.json`; ADR-221: item 4, `profile-data-sealed` dropped, the seal alone]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-085 item 4 (how profile data is kept read-only); 07 §4
- **Issue / PR:** #360

## Decision
Owner decision of 2026-12-24 (#360). `risk:high` (profile data).
1. **The seal.** `skein.profiles` and `skein.profile.data` stay read-only, and each gets an `apply` in
   `nix/modules/skein/profiles.nix` that lets its value be read only if:
   - `profiles.nix` alone declares the option: its `declarations` are exactly `[ (toString ./profiles.nix) ]`;
   - every file that defines it is `profiles.nix` or, for `skein.profiles` only, a file under `nix/tests/` (the policy
     of `checks.profile-data-sealed`). Only `profiles.nix` defines `skein.profile.data`.

   Otherwise reading the value fails evaluation with ``Profile data is sealed (ADR-085 item 4, ADR-122): `skein.profiles'
   may be declared only in <profiles.nix>, but it is declared in: <files>`` (or `defined`, with the files that may
   define it). Nothing built from the value evaluates: `profiles.json`, the selected profile, the A-checks, the system.
2. **Files are compared whole**, as the module system records them (`toString` of the path a module was imported
   from). A `profiles.nix` in another directory is another file, and a module that takes the data file's name with
   `_file` adds a second declaration.
3. **A test that replaces the data** disables the keyed module as before (ADR-085 item 4) and names its own file with
   `_file` (`nix/tests/regulatory/default.nix`, `nix/tests/eval-profiles-readonly.nix`): the module system records an
   inline module as `<unknown-file>`, which the seal refuses.
4. **Checks.** `eval-profiles-readonly` adds cases that must fail evaluation: a second declaration of `skein.profiles`
   whose submodule adds a pair, one whose submodule sets a field with `mkForce`, one that adds nothing, one under the
   data file's name, a second declaration of `skein.profile.data`, and a host that replaces the data module.
   `profile-data-sealed` stays: it finds the key in the source, the seal finds the files at evaluation.

## Why
- `readOnly` counts the definitions of an option, one per module. A second `mkOption` of `skein.profiles` is a
  declaration: the module system merges it into the first (two submodule types merge into one), and the `config` of
  its submodule becomes part of the type, so it changes the data without defining the option. Verified on
  `nixosConfigurations.sim-node` (cc37a3d, #360): `etsi`'s `allowedPairs` got a duplicate pair, so the node's
  `chan-seq-v1` order changed and it no longer meshes with the others; `mesh24`'s `maxEirpDbm` was lowered to 10 with
  `mkForce`; neither failed an assertion. `skein.profile.data` was open the same way. `profile-data-sealed` greps for
  the data module's key, which a declaration does not need.
- The declarations are where the merge happens, so they are what the seal checks: a second declaration adds its file to
  them whatever it sets (`type`, `readOnly`, nothing at all). It cannot bring its own `apply` either: the module system
  refuses two declarations of one option that both set it.
- `apply` rather than an assertion: the system build checks assertions, but `profiles.json`, `nix/fixtures.nix` (the
  Rust fixtures), the defaults that other options take from the profile and `nix eval` read the value directly. With
  `apply`, no reader sees altered data.
- The check of the definitions makes the policy of `profile-data-sealed` hold at evaluation: the grep finds the key only
  as written, so a key built from parts (`"skein/" + "profiles-data"`) passed it; the seal refuses the definition that
  replaces the data, from whichever file outside `nix/tests/`.

## Rejected alternatives
- **An assertion on the declarations** (the issue's first idea): only the system build checks it, so the readers above
  still see the altered data, and `assertions = lib.mkForce [ ]` would drop it together with the A-checks.
- **A type that refuses to merge** (`typeMerge = _: null` on the profile type): refuses only a declaration that sets a
  `type`, and only when this one is merged first (the module system calls the earlier type's `typeMerge`); a
  declaration without a type still merges.
- **Comparing file names** (`baseNameOf`): a `profiles.nix` in another directory would pass.
- **Accepting `<unknown-file>` definitions, for the tests:** every inline module of a host's module list has that name
  too.
- **Grepping the source for declarations of the option** (extending `profile-data-sealed`): finds only the spellings it
  knows, and never a module from outside the repository.

## Consequences
- `nix/modules/skein/profiles.nix`: the seal on both options. `nix/tests/regulatory/default.nix`: its replacement module
  names its file. `nix/tests/eval-profiles-readonly.nix`: the new cases; a case may read `skein.profile.data`. 07 §4;
  ADR-085 is marked.
- `profiles.json`, every shipped value and the systems are unchanged: `sim-node`'s `drvPath` is the same.
- **Limits:** the seal lives in `profiles.nix`, so a module that disables `profiles.nix` itself removes the seal with
  the data and the A-checks, and a module can claim a file under `nix/tests/` with `_file`. Both are explicit, like any
  edit of `profiles.nix`, and left to review.
- **Open:** `/etc/skein/profiles.json` is an ordinary `environment.etc` entry, which a host can still replace with
  `lib.mkForce` (#368).
