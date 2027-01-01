# ADR-221 Nix review: one package scope, fewer repository checks, a reorganised tree, nix-unit, generated option docs

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-085 item 4 (the key check) and item 7 (how modules get their packages), ADR-099
  items 1–2 (which modules get the flake's inputs), ADR-122 item 4 (`profile-data-sealed` stays); the checks S3.01t
  (`core-purity`) and S3.02q (`test-code-placement`) added; AGENTS.md *Dependencies*; 07 §1, §3, §4, §6
- **Issue / PR:** Nix review of 2027-01-01; S0.29 (decision), S0.30–S0.45 (implementation)

## Decision
Owner decisions of 2027-01-01, after a review of all Nix code (flake modules, package scope, `nix/rust.nix` and
`nix/lib/crates.nix`, NixOS modules, packages and patches, eval and VM tests).

1. **One package scope per configuration.** `nix/modules/packages.nix` (key `skein/packages`, a function of the flake
   inputs the crates need) gives every module the module argument `skeinPkgs`, built once from the configuration's
   nixpkgs, crates included. The flake exports every NixOS module together with it; no module imports `nix/pkgs`
   itself. The kernel modules Skein builds get package options that default to the scope's build for the booted
   kernel, as nixpkgs' `boot.zfs.modulePackage`: `skein.batman.modulePackage` (the route of the fast-repair patch,
   S5.03), `skein.kernel.cfg80211Package`, `skein.hwsim.modulePackage`. `skein.simhost.package` defaults to
   `skeinPkgs.rust.packages.skein-sim`.
2. **Repository checks dropped:**
   - `checks.workspace-deps`: cargo-deny's `[bans.workspace-dependencies]` (`duplicates = "deny"`,
     `include-path-dependencies = true`) and `multiple-versions = "deny"` keep one version of each dependency;
     Cargo's `unused_workspace_dependencies` lint keeps the table to what is used. AGENTS.md's rule stays.
   - `checks.core-purity` and `checks.test-code-placement`: their rules stay in AGENTS.md, kept by review. The
     binaries' source filter (ADR-176 item 5) stays.
   - `checks.profile-data-sealed` (`risk:high`, owner decision): the seal (ADR-122 items 1–3) refuses any definition of
     the data outside `profiles.nix` and `nix/tests/`, and a host that disables the data module by its key without
     defining the data fails evaluation on the undefined option.
   - `checks.sim-node-closure` becomes `legacyPackages.<system>.reports.sim-node-closure`: it reports a size and never
     fails.

   Kept: `crate-deps`, `test-util-dev-only`, `passphrase-binaries`, `rust-version` and every other check.
3. **Layout:**

   | Path | Content |
   |---|---|
   | `nix/pkgs/rust/` | the crane build (from `nix/rust.nix`) and the crate rules (from `nix/lib/crates.nix`) |
   | `nix/checks/` | repository checks that are no test of the Nix code: `header-numbers`, `regdb-dfs`, `node-rust-packages`, `sim-scenarios`, `rust-fixtures/` with the fixtures table (from `nix/fixtures.nix`) |
   | `nix/reports/` | outputs that report and never fail (`sim-node-closure`) |
   | `nix/lib/profiles-l5.nix` | the L5 reference data (from `nix/modules/skein/`: data, not a module) |
   | `nix/tests/eval/` | the eval tests (`eval-*.nix` without the prefix) |
   | `nix/tests/vm/lib/`, `nix/tests/vm/experiments/` | the VM tests' helpers; the experiments |

   A move keeps the basename of every file a derivation copies, so its store path stays. `profiles.nix` does not move
   (the seal names its own path).
4. **Eval tests on nix-unit** (nix-community): a case table is a nix-unit suite, and a case that must fail names its
   error (`expectedError.type`, `expectedError.msg`). Tests that compare built files (`eval-defaults`,
   `eval-profiles`) stay derivations. How nix-unit runs (its flake-parts module with a flake input, or nixpkgs'
   `nix-unit` in a check of our own) is chosen by S0.39's measurements and recorded in its PR.
5. **Tests are called with `lib.callPackageWith`;** the simulator's VM tests share one runNixOSTest module; their
   scenarios are Nix values rendered by `pkgs.formats.toml`; VM tests are found in their directory
   (`lib.packagesFromDirectoryRecursive`), so a new test needs no edit of the flake modules.
6. **The in-tree kernel modules Skein patches** (cfg80211, mac80211_hwsim) share one builder, each with the guard that
   nixpkgs' kernel patches leave its directory alone.
7. **The NixOS options reference is generated** by `nixosOptionsDoc`, committed (AGPL-3.0-or-later, as the code it is
   generated from) and checked like the Rust fixtures; 07 §4 points to it instead of restating the options.

## Why
- **Item 1:** four modules built a private package scope (`linux-skein.nix:20`, `batman-adv.nix:16`,
  `mac80211-hwsim.nix:15`, `simhost.nix:18` at `025d7021`), so nothing could override batman-adv, cfg80211 or hwsim,
  and ADR-085 item 7's route for S5.03 did not exist. `skein.simhost.package` was nullable and set by hand in the host
  and in 15 VM tests: the wiring ADR-099 rejected for daemons.
- **Item 2:** `core-purity` and `test-code-placement` parsed Rust with Nix regular expressions (about 250 lines in
  `nix/lib/crates.nix` and 350 lines of tests; raw strings misread, a 200-character window); `test-code-placement`
  only saved rebuilds, as a production module the source filter left out already fails the build (E0583).
  `workspace-deps` repeated cargo-deny; `profile-data-sealed` repeated the seal, which since ADR-122 refuses the files
  the grep looked for, a key built from parts included; `sim-node-closure` could not fail. Evaluating each check's
  derivation took 0.21 s (`core-purity`) and 0.44 s (`test-code-placement`) against 0.21 s for `rust-version` (local,
  2027-01-01): the cost dropped is code, not time.
- **Item 3:** `nix/rust.nix` and the fixtures table sat outside the directories they belong to (the package scope
  imported `../rust.nix`); `nix/tests/` mixed eval tests, repository checks and the reference node; the VM tests'
  helpers sat beside the tests.
- **Item 4:** six hand-written harnesses; a case that must fail passed on any error, since `builtins.tryEval` reports
  only success: an unrelated break turned every negative case green. nix-unit evaluates each case through the
  evaluator's C++ API and compares the error's type and message; nixpkgs 26.11 ships it (2.35.1, built against Nix
  2.35).
- **Items 5–7:** 16 call sites passed the same four arguments, 15 VM tests copied the simhost machine block and 13
  built their scenarios from text templates; the cfg80211 and hwsim builders were about 90% alike and only cfg80211
  checked nixpkgs' kernel patches; 07 §4 restated every option, default and note by hand.

## Rejected alternatives
- **Making every module file a function of the flake inputs:** each file changes; the keyed provider does it once.
- **A `syn`-based tool for the two source checks:** own code for rules that review keeps.
- **`lib.debug.runTests`:** cannot test an evaluation error.
- **Keeping 07 §4 by hand with a parity check:** the generated reference is the parity.
- **Moving the files after the open pull requests that edit them merge:** the renames are plain `git mv`, which git
  follows when either side rebases.

## Consequences
- **Docs:** each implementing task updates what it changes: 07 §1 (layout), §3 (inputs), §4 (pointer), §5.2, §6.2,
  §6.3; AGENTS.md (repository map, *Dependencies*, *Daemons*, *Tests*); `crates/skein-netlink/AGENTS.md`.
- **New tasks:** S0.30–S0.45 in 12 §5 (group S0c, milestone `M0c Nix review`).
- **Lost:** a dependency only one crate uses may carry its own version; core purity and test placement are kept by
  review, not by a machine.
