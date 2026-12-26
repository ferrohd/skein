# ADR-162 CI: fewer jobs per run, the simulator's inputs built once, runs sized to the change

- **Status:** Accepted
- **Date:** 2026-12-26
- **Amends / supersedes:** amends ADR-106 items 1 and 3; 12 §3
- **Issue / PR:** #580 (S0.21); implemented by S0.22–S0.25 (#581–#584)

## Decision
Owner decisions after the CI analysis of 2026-12-26.
1. **The simulator's inputs are built once.** `plan` builds the derivations every sim VM job shares,
   `legacyPackages.x86_64-linux.ci.prebuild` (skein-sim and the sim-node toplevel), before the matrix starts, only
   what no binary cache holds (`nix run .#ci -- prebuild x86_64-linux`), and pushes them to Cachix. The step may fail
   without failing `plan`: a compile error is reported by the jobs that build the crates, and never hides the matrix.
2. **Fewer, fuller jobs** (amends ADR-106 item 1):
   - a check that needs KVM is a job of its own unless the flake groups it with other KVM checks; a job's KVM checks
     are then built one at a time, so VM tests still never share a runner's CPUs. `vm-platform` groups the VM tests
     that do not depend on the crates: `vm-smoke`, `vm-kernel`, `vm-batman`, `vm-wpa-supplicant`, `vm-simhost`. A new
     KVM check gets a job of its own unless a reviewed change adds it to a group;
   - `rust`: the Rust tests (nextest, both doc test checks), clippy, rustdoc, cargo-deny and treefmt, which share the
     toolchain and the development dependency build (replaces `rust-tests` and `rust-lints`);
   - on x86_64, `checks` also builds the packages (replaces `packages`);
   - aarch64 is one job, with every derivation it builds (ADR-106 item 2 unchanged);
   - the DCO sign-off check is a step of `plan` on pull requests, not a job.

   A pull request's run then has 16 build jobs (x86_64: `rust`, `eval-tests`, `checks`, `vm-platform`,
   `vm-wmediumd` and the 10 sim VM jobs; aarch64: one), plus `plan`, `gate` and, when they run, the advisories.
3. **Runs sized to the change** (amends ADR-106 item 3):
   - a pull request whose every changed file is under `docs/`, or is a Markdown file outside `crates/` and `nix/`,
     runs only the x86_64 jobs that hold the checks reading the whole tree: `checks` (links, REUSE) and `rust`
     (formatting; the Rust checks there stay cached), so a file of another kind added under `docs/` is still
     formatted; a test of the file classification runs in `nix flake check`;
   - a push to `main` (and a manual run) dry-runs every job's derivations in `plan` and starts only the jobs with a
     derivation that no binary cache holds; pull requests keep ADR-106's plan, which does not.

## Why
The CI analysis of 2026-12-26 (281 runs of `ci.yml` since ADR-106, 2026-12-21 to 26; full logs of five runs):
- **Most of a pull request's wall time is queueing:** summed over the PR runs, 55.0 of 77.6 hours of wall time
  (71%) were spent waiting for a runner. The Free plan's 20 concurrent jobs are shared by both architectures; 19–20 jobs ran at once
  for 42% of the busy time. A PR run asked for 27 jobs (24 build jobs, `plan`, DCO, `gate`) and about 53
  runner-minutes; bursts of 33 runs within 15 minutes took 60–85 minutes to drain.
- **The sim VM jobs compiled the same binary:** with free runners, each of the 10 sim VM jobs and `packages` compiled
  skein-sim (77–129 s each, run 51923660946), about 16 runner-minutes per Rust PR; under load, later jobs found it in
  Cachix (run 51924926446: four skipped it).
- **Jobs that hold slots for nothing:** each job costs about 34 s before it builds anything (setup, `nix run .#ci`,
  evaluation, push; median of 120 logged jobs). The five VM tests of `vm-platform` were cached in 153–164 of 165 PR
  runs, aarch64's `checks` (only `kernel-config`) in all of them. `rust-tests` and `rust-lints` each downloaded the
  730 MiB development dependency build; cargo-deny and treefmt pulled the 1.3–1.7 GiB toolchain into `checks`.
- **Cached runs ran every job:** a push to `main` after a squash merge, usually fully cached, ran 24 jobs (16–18
  runner-minutes; run 51923521725); a pull request that changed three files under `docs/` (#510) ran 24 build jobs
  (17 runner-minutes) and waited 40 minutes for runners.
- **ADR-106's reasons still hold where they apply:** VM tests must not share a runner's CPUs (mesh-3 missed a
  timeout by 1.3 s under contention, ADR-106), which running a group's VM tests one at a time keeps; a plan that
  evaluates every derivation costs pull requests about two minutes before any build, which a push to `main` can
  afford, since nobody waits for it. Markdown reaches derivations only through the flake's source (`docs-links`,
  `reuse`, `treefmt`, `rust-fixtures`): no crate includes a Markdown file and no Nix file reads `docs/` (checked
  2026-12-26).

## Rejected alternatives
- **A separate prebuild job and a second matrix for the VM jobs:** one more runner and its fixed cost (about 34 s,
  plus the wait for a runner) on the critical path of every Rust PR, for the same saving.
- **Draft pull requests without VM jobs** (owner, 2026-12-26): every pull request runs the full set.
- **A merge queue:** GitHub offers it only for repositories owned by an organisation; Skein's is a personal account
  (12 §1).
- **Path filters in `on:`:** a workflow that does not run leaves the required `gate` check pending.
- **Self-hosted or larger runners, hosted Nix CI, nix-eval-jobs:** rejected in ADR-106; nothing changed.
- **One job for all small checks and VM tests together:** a fully uncached run (a kernel bump) would serialise
  `vm-wmediumd` (about 4 min) behind the others and exceed the sim VM jobs' critical path.

## Consequences
- **Code:** `nix/flake/ci.nix` (groups, `ci.prebuild`), `tools/ci.py` (`prebuild`, KVM checks one at a time,
  `jobs --uncached-only`, the docs-only classification), `.github/workflows/ci.yml` (`plan` with Cachix, the prebuild
  and DCO steps; no `dco` job).
- **Docs:** 12 §3 describes the jobs as each task lands (S0.22–S0.25); ADR-106 is marked; 07 §3's outputs gain
  `ci.prebuild` with S0.23.
- **Measurement:** milestone `M0b CI throughput`'s exit criteria (12 §2): a PR run fits under the 20-job cap, a cached
  push runs only `plan` and `gate`, and a Rust PR run costs at most 35 runner-minutes. Each implementing PR reports its
  own CI run against the runs above.
- **Follow-ups:** the sim VM tests' scenario timelines (`vm-sim-power`, 415 s, sets the critical path of 142 of 165
  PR runs) are test design and need their own owner decision.
