# ADR-106 CI: a runner per job of the flake, cached derivations skipped, one gate check **[Amended by ADR-162: items 1 and 3, fewer jobs per run, the simulator's inputs built once, runs sized to the change]**

- **Status:** Accepted
- **Date:** 2026-12-21
- **Amends / supersedes:** ADR-085 (S1.13: the aarch64 jobs leave out the checks whose result cannot differ by
  architecture); 12 §3; 07 §3 (outputs)
- **Issue / PR:** #266

## Decision
Owner decision after the CI analysis of 2026-12-21.
1. **The flake defines the jobs:** `legacyPackages.<system>.ci.jobs.<job>.<name>` (`nix/flake/ci.nix`) holds every
   package and every check, grouped:
   - each check that needs KVM (a NixOS VM test) is a job of its own, named after it;
   - `rust-tests` (nextest, doc tests) and `rust-lints` (clippy, rustdoc): each pair shares a dependency build;
   - `eval-tests`: the eval and assertion tests (`eval-*`, `regulatory-checks`), which evaluate NixOS systems;
   - `packages`: every package; a check that is the same derivation as a package (batman-adv, …) is built here;
   - `checks`: every other check, and on x86_64 `flake-outputs`, which evaluates the outputs no job builds
     (`nixosConfigurations`, dev shells, formatters, apps), so an evaluation error there still fails CI.
2. **aarch64 builds only what can differ by architecture:** the packages and the checks, except those that need KVM
   (GitHub's arm64 runners have none, actions/runner-images#14062) and the `archIndependent` list of `ci.nix`:
   formatting, lints, docs, licences, repository rules and the dev shell. A new check runs on both systems unless it
   joins that list.
3. **`ci.yml`:**
   - `plan` lists the jobs (`nix run .#ci -- jobs`);
   - `build` runs each job on a runner of its system (`ubuntu-24.04` with KVM, `ubuntu-24.04-arm`) with
     `nix run .#ci -- build <system> <job>`;
   - `gate` passes when every other job passed or was skipped: the one check a ruleset needs to require, since the
     matrix's job names follow the flake.
4. **A job builds only what no cache holds:** `tools/ci.py` evaluates each of the job's derivations in a dry run of its
   own, two at a time, and builds those with an output that is neither in the local store nor fetchable from a binary
   cache. A cached derivation is neither built nor downloaded. If Nix's dry-run report cannot be read, every derivation
   counts as uncached: slower, never skipped. A derivation that fails to evaluate fails the job after the others are
   built. Build runners set `always-allow-substitutes`, so the outputs of trivial builders count as cached too. Each
   job writes a table of its derivations, their state and evaluation time to the job summary.
5. **cargo-deny advisories** run when a pull request changes `Cargo.lock` or `deny.toml`, on every push to `main`, on
   manual runs and nightly. A new advisory against an unchanged `Cargo.lock` no longer fails unrelated pull requests;
   the nightly run and the next push to `main` report it.
6. **Removed:** the build sets `ci.checks-no-kvm`, `ci.checks-kvm` and `ci.packages`, and the
   `nix flake check --no-build --all-systems` step. Locally, `nix flake check` still builds every check, and
   `nix run .#ci -- build <system> <job>` runs one job as CI does.

## Why
Measured on 2026-12-21, before this ADR (six jobs: lint + eval, VM tests, packages, aarch64, advisories, DCO):
- **Cached work was downloaded:** the push to `main` of run 50885358552 had every derivation in Cachix and still took
  4.5 min: evaluation 2:00, then 2:16 for `nix build` of the x86_64 check set, which realises (downloads) everything
  it names. That set's closure is 2.4 GiB, because crane's check outputs reference the toolchain (1.3 GiB) and the
  dependency artefacts. The lint job copied 334 paths, the aarch64 job 327 and the advisories job 140, to build 3
  derivations each.
- **VM tests shared one runner:** all 8 ran on one 4-vCPU runner; their test scripts took 51–137 s under that
  contention (run 50874489980, `mesh-3` the longest), and the one red run of the review stack (#258) was `mesh-3`'s
  reboot subtest missing its 90 s timeout by 1.3 s. That job set a Rust PR's critical path (5.7 min).
- **Runners are free, jobs are capped:** the repository is public, so hosted runners cost nothing; the Free plan allows
  20 concurrent jobs across both architectures. Grouping keeps a run at 17 build jobs today; a VM test gets its own.
- **Evaluation is the cost of a cached job, and it does not parallelise centrally:** three eval tests dominate it
  (locally: `regulatory-checks` ~18 s, `eval-pending` ~10 s, `eval-options` ~6 s; the whole flake 41 s).
  nix-eval-jobs (also under nix-fast-build) turns the garbage collector off in its workers (`GC_DONT_GC`): one worker
  on `regulatory-checks` grew to 7–14 GiB, beyond a 16 GB runner, and four workers took 52 s, longer than
  `nix flake check --no-build --all-systems`, because workers share no evaluation. Evaluating each job on its own
  runner spreads the cost instead; listing the jobs takes about a second.
- **Within a job, two evaluations at a time:** one `nix build` of several installables evaluates them in turn
  without sharing work. On a 4-vCPU runner, the checks job (then with the eval tests) took as long with four
  processes as with two, each evaluation slower with four (runs 50908029128, 50908050680): two halve the memory. The
  eval and assertion tests were two thirds of that job's evaluation (107 of 157 s), so they have a runner of their
  own.
- **Measured with this ADR** (PR #267, 17 jobs):
  - every derivation cached (run 50909502073, second attempt): 2:25; plan 25 s, most jobs 25–50 s, `eval-tests`
    1:49 (`regulatory-checks` evaluates in 48 s);
  - a comment added to a crate (run 50910624419): 6:12. Most jobs end within 2 min; the simhost VM tests build
    skein-sim and the node system (about 2 min), then run: `vm-sim-links` 199 s (its scenario runs to t ≈ 140 s),
    `vm-mesh-3` 139 s;
  - each VM test on its own runner at one vCPU (run 50905679355): `mesh-3` 143 s, `sim-testbed` 105 s, `simhost`
    30 s.
- **Architecture:** formatting, lints, docs, licences and the eval tests give one answer on both systems; compiled
  code (nextest's floating point in `sim-rng`, doc tests), packages and the kernel configuration can differ.

## Rejected alternatives
- **The six jobs plus a skip of cached work:** the VM tests would still share one runner.
- **A plan that evaluates every derivation and starts runners only for uncached jobs:** about two minutes of serial
  evaluation on a runner before any build starts, on every pull request.
- **nix-eval-jobs or nix-fast-build for that plan:** the memory and time measured above.
- **A static matrix in `ci.yml`:** every new VM test would need a workflow edit (S1.13 wants none).
- **Hosted Nix CI services (Garnix, Hercules CI, nixbuild.net) or self-hosted runners:** 12 §3 keeps CI on
  GitHub-hosted runners; a self-hosted runner would run fork pull requests on the owner's machine.
- **Larger runners:** billed even for public repositories.
- **VM tests on aarch64:** no KVM on GitHub's arm64 runners; TCG emulation is many times slower.

## Consequences
- **Workflow:** `ci.yml` has `plan`, `build` (one job per flake job, e.g. `vm-mesh-3 (x86_64-linux)`), `advisories`,
  `DCO sign-off` and `gate`. A cached run ends once every job has evaluated; a VM test no longer shares its runner.
- **Owner action:** a `main` ruleset requiring `gate` turns "CI must be green" into a rule (repository setting).
- **Code:** `nix/flake/ci.nix` (`ci.jobs`, `apps.<system>.ci`); `tools/ci.py`.
- **Docs:** 12 §3; 07 §3 (outputs); `AGENTS.md` (commands); ADR-085 is marked.
- **Follow-ups:** the simhost VM tests at 2 vCPU and 2 GiB (#270); smaller outputs of the Rust checks
  (`doInstallCargoArtifacts`, #268); S2.16's nightly and next-kernel workflows reuse `nix run .#ci`;
  a cheaper evaluation of `regulatory-checks` and `eval-pending` would shorten every cached run.
