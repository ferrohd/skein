# Skein — Execution Plan (start → finish)

Version 1 · 2026-12-17 · Lives in `docs/plan/12-execution.md`.
Inputs: `docs/plan/` Rev 2.2 (README, 01–11, ADR-001…070). This file turns the roadmap (09) into an ordered,
agent-ready backlog. Where this file and 01–11 disagree on *what* to build, 01–11 win; this file decides *order and
working method*.

---

## 1. Working method

| Topic | Decision |
|---|---|
| Who builds | Owner + AI coding agents; **one agent at a time** (strictly sequential backlog) |
| Sequencing | **Layer by layer**: each layer finished (tests green) before the next |
| Software phase | **Sim core** (S0–S10), then **apps in simulation** (A1–A7) while hardware is pending; hardware phases (H1–H10) start when the hardware collaborator joins |
| Hardware | Arrives later with a collaborator; the software phase delivers a hand-over package (S10) |
| Repo | Personal GitHub account, public, monorepo `skein` (layout: `07-software.md` §1), AGPL-3.0 |
| Tracking | GitHub Issues + Milestones generated from §5 (script in S0.03); one issue = one PR |
| Issue size | Agent-sized, ½–1 day; an agent may split an issue that turns out larger (new issues, same milestone) |
| Review | Owner reviews **every** PR; CI must be green; squash merge; trunk-based (`main`) |
| CI | GitHub-hosted runners only (public repo: 4 vCPU / 16 GB). PR: fmt, lint, unit, VM tests with 3–5 nodes. Nightly: simulator at ~20 nodes. 50-node runs: owner's 64 GB machine, on demand, mandatory before each milestone exit (REQ-NET-01 is verified there) |
| Decisions | An agent that hits an open question stops, labels the issue `needs-decision`, and proposes options; decisions become ADRs (`docs/adr/`) |

### 1.1 Issue template (every issue in §5 is created with this body)
```
Context:     links to docs/plan sections / ADRs / prior issues
Goal:        one paragraph
Scope:       bullet list (files/crates/modules touched)
Out of scope: bullet list
Acceptance:  commands/tests that must pass (CI job names, `nix build .#…`, `cargo nextest …`, VM test name, sim scenario)
DoD:         code + tests + docs updated (plan docs if behaviour changes) + CI green + changelog line
```

### 1.2 Labels
`phase:S0…S10`, `phase:A1…A7`, `phase:H1…H10` · `area:nix|sim|radiod|gossipd|linkd|batman|gateway|dashboard|ctl|image|proto|cotd|pttd|videod|eudd|docs|ci`
· `type:feat|test|infra|docs|study` · `risk:high` (kernel, security, regulatory, data loss) · `needs-decision` · `blocked`.

### 1.3 Definition of done (all issues)
Code formatted and linted; unit tests (+ VM/sim test when behaviour is networked); no new `unsafe` outside FFI;
REUSE headers; docs updated in the same PR; CI green; reviewed by the owner.

### 1.4 Agent rules (go into `AGENTS.md`, S0.02)
Read `AGENTS.md`, the issue's Context links and `docs/plan/README.md` first · never change ADRs silently (new ADR) ·
never weaken tests to pass · never touch regulatory limits/assertions without `risk:high` + owner decision ·
no secrets in the Nix store · keep PRs small · run `nix flake check` locally before pushing · ask (label
`needs-decision`) instead of guessing values not present in the docs.

---

## 2. Phases and milestones

| Phase | GitHub milestone | Content | Exit criteria |
|---|---|---|---|
| S0 | `M0 Bootstrap` | repo, AGENTS.md, flake, CI, workspace | CI green on PRs; issues/milestones generated |
| S0b | `M0b CI throughput` | fewer runner-minutes and jobs per CI run, cheaper evaluation, the simulator's inputs built once (ADR-162) | a PR run fits under the 20-job cap; a cached push runs only plan and gate; runner-minutes per Rust PR run ≤ 35 |
| S0c | `M0c Nix review` | one package scope per configuration, fewer repository checks, a reorganised `nix/`, eval tests on nix-unit, a generated options reference (ADR-221) | no module imports `nix/pkgs` itself; every negative eval case names its error; 07 §4 generated |
| S1 | `M1a Platform & profiles` | `skein.*` modules, etsi profile + assertions, config schema, packages (kernel, batman, wpa_supplicant, wmediumd) | T8 + T28 (eval/unit) pass; packages build |
| S2 | `M1b Simulator` | simhost, hwsim nodes, static mesh, skein-sim (scenarios, mobility, propagation, events, traffic, airtime, reports) | `mesh-3` VM test; 20-node nightly; 50 nodes locally |
| S3 | `M1c Networking core` | skein-radiod (nl80211, wpa_supplicant, regdomain/DFS, batman, bridge, nft, DSCP/tc, dnsmasq, anycast, chrony) | T4, T13, T22, T24 (radiod part), T25, T28 in sim/VM |
| S4 | `M1d Mesh services` | skein-gossipd, skein-linkd | T15, T16, T30; RadarEvent end-to-end |
| S5 | `M1e Fast repair` | batman-adv patch Part A | T3/T12 p95 ≤ 1.5 s dual-band; no loops in churn/gray-zone |
| S6 | `M1f Gateway` | NAT gateway, gw selection, uplink health, EUD default route | T23 ≤ 30 s; VM `gateway-2` |
| S7 | `M1g Dashboard & CLI` | skein-dashboard, skeinctl | HTTP/VM integration tests |
| S8 | `M1h OS image` | x86 UEFI image: repart, erofs+verity, UKI, systemd-boot, sysupdate A/B, watchdog, factory reset, release artefacts | T18, T26 (VM), T27 (VM) |
| S9 | `M1 Sim core` | overhead/timer study, dual-band study, 50-node run, exit review | T1, T2, T7, T11 reports; tag `v0.1.0-simcore` |
| S10 | `M1x Hardware hand-over` | platform contract, hardware requirements spec, bring-up images + checklists | collaborator can start without asking for basics |
| A1–A7 | `M2s Apps in sim` | cotd, pttd, videod, eudd logic, containers, (optional) phones-in-sim, sim acceptance | AT-v1 software steps in sim; tag `v0.2.0-simapps` |
| H1–H10 | roadmap milestones MR, G1, M2–M6 | hardware phases (outline §6) | per `09-roadmap.md` |

Dependency chain (strict, one agent): S0 → S1 → S2 → S3 → S4 → S5 → S6 → S7 → S8 → S9 → A1 → … → A7 → S10 → H*.
Owner decision 2026-12-26: `M0b CI throughput` (S0.13–S0.28) is taken up now, before S2's remaining tasks, because
every task after it pays for CI.
Owner decision 2027-01-01: `M0c Nix review` (S0.29–S0.45) is taken up now, beside S3, stacked on the open pull requests
that edit the same files (ADR-221).
Owner decisions: the hand-over package (S10) is produced **after the apps phase**; if the hardware collaborator
arrives earlier, **all A-phases are finished first**, then S10, then H1.

---

## 3. CI and test-infrastructure decisions

- PR workflow (`ci.yml`, ADR-106, ADR-162), built from the flake's CI jobs (`legacyPackages.<system>.ci.jobs`: every
  package and every check, grouped; S1.13), so a new check or package needs no workflow edit. *plan* checks a pull
  request's DCO sign-off, lists the jobs, and builds what every sim VM job needs (skein-sim and the sim-node system,
  `nix run .#ci -- prebuild x86_64-linux`) unless a binary cache holds it; a failure there leaves the jobs to report it.
  A pull request whose every changed file is under `docs/`, or is Markdown outside `crates/` and `nix/`, runs only
  *checks* and *rust* on x86_64, whose docs-links, reuse and treefmt read it (`nix run .#ci -- jobs --base HEAD^1`;
  `checks.ci-tool` tests the classification). On a push to `main` or a manual run, which nobody waits for, *plan* dry-runs every job's
  derivations and lists only the jobs with one that no binary cache holds or that fails to evaluate (`nix run .#ci --
  jobs --uncached-only`): a push whose every derivation was built for its pull request runs *plan*, *gate* and the
  advisories.
  Each job runs on a runner of its own and builds only the derivations no binary cache holds (`nix run .#ci -- build
  <system> <job>`); *gate* passes when every other job passed or was skipped.
  x86_64: *rust* (nextest, doc tests, clippy with warnings denied, rustdoc, cargo-deny, treefmt), *eval-tests* (eval
  and assertion tests), *checks* (the packages, reuse lint, links, the dev shell, and the evaluation of every other
  output), *vm-platform* (the NixOS VM tests that do not depend on the crates, one at a time), and one job per other
  NixOS VM test (3–5 nodes, KVM); aarch64 (`ubuntu-24.04-arm`, no KVM): one job with the packages and the checks whose
  result can differ by architecture. cargo-deny advisories run when a pull request changes `Cargo.lock` or `deny.toml`,
  on every push to `main`, and in a nightly schedule of `ci.yml` that runs only them, so new advisories against an
  unchanged `Cargo.lock` surface.
- Nightly (`nightly-sim.yml`): simulator scenario set at ~20 nodes (memory budget ≤ 12 GB on a 16 GB runner); reports
  uploaded as artefacts; failures open an issue automatically.
- Local (`nix run .#sim -- --nodes 50 <scenario>`): 50-node runs on the owner's machine; results committed under
  `sim/reports/` summary + linked from the milestone exit issue.
- Binary cache: Cachix public cache (S0.09).
- E-1 (verified in S0.07, 2026-12-17): GitHub-hosted `ubuntu-24.04` runners expose `/dev/kvm`; after a udev rule
  opens it to the Nix build users, the `vm-smoke` test reports `systemd-detect-virt` = `kvm` (boot + test ≈ 25 s).
  `cachix/install-nix-action` writes that rule before it installs Nix (its `enable_kvm`, on by default; S0.27).
  Fallback if this ever changes: `requireKvm = false` (TCG) for 3-node tests, fewer VM tests.
- Kernel: latest stable (`linuxPackages_latest`, NixOS 26.11), pinned per release (ADR-062); CI builds the next
  kernel early (weekly job, S2.16).

---

## 4. Simulation scale policy (deviation recorded)
Owner decision: CI runs fewer nodes. PR = 3–5 nodes; nightly ≈ 20 nodes; 50 nodes only locally before milestone exits.
`08-simulation-testing.md` and REQ-NET-01 keep "50 nodes in sim"; verification evidence for 50 nodes is the local
report attached to the milestone exit issue. (Update 08 §1 in S0.11.)

---

## 5. Backlog — software phase (agent-ready issues)

Columns: **ID · Title · Depends · Acceptance** (short; full text goes into the issue body). References: `0X §n` =
`docs/plan/0X-*.md` section.

### S0 — Bootstrap (`M0`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S0.01 | Create repo `skein` (personal account), LICENSE AGPL-3.0, `LICENSES/` (AGPL-3.0-or-later, GPL-2.0-only, CERN-OHL-S-2.0, CC-BY-SA-4.0), README stub; copy `docs/plan/` + this file as `docs/plan/12-execution.md` | — | `reuse lint` passes locally |
| S0.02 | `AGENTS.md` (rules §1.4, commands, repo map, test levels, ADR process), `CONTRIBUTING.md` (DCO, Conventional Commits), PR + issue templates (§1.1) | S0.01 | files present; templates render on GitHub |
| S0.03 | Script `tools/gh-backlog` (Rust or shell) that creates labels, milestones and issues from `docs/plan/12-execution.md` §5 tables (idempotent) | S0.02 | dry-run prints all issues; real run creates them once; re-run creates nothing |
| S0.04 | Flake skeleton: inputs `nixpkgs` (`nixos-26.11`), `crane`, `treefmt-nix`, `git-hooks.nix`; `devShells.default` (07 §2) | S0.01 | `nix develop` works; `nix flake check` passes |
| S0.05 | treefmt (rustfmt, nixfmt, taplo) + pre-commit hooks (fmt, clippy-fast, reuse) | S0.04 | hooks run; `nix fmt` clean |
| S0.06 | Rust workspace: `skein-common`, `skein-proto` (prost build), `skeinctl --version`; nextest + cargo-deny config | S0.04 | `cargo nextest run` green; deny passes |
| S0.07 | CI `ci.yml` on PR/push (§3) incl. a trivial NixOS VM test to prove KVM on hosted runners (E-1) | S0.05, S0.06 | workflow green; VM test runs with KVM (or E-1 fallback documented) |
| S0.08 | CI aarch64 job (`ubuntu-24.04-arm`) building all crates | S0.07 | job green |
| S0.09 | Cachix public cache wired into CI and devShell docs | S0.07 | second CI run hits cache |
| S0.10 | Pin batman-adv release (latest at bootstrap) + kernel policy note in flake (ADR-062) | S0.04 | `nix build .#batman-adv` builds against `linuxPackages_latest` |
| S0.11 | Docs housekeeping: `docs/adr/` template + index; update `08` §1 with the CI scale policy (§4) | S0.02 | docs build/links checked (lychee or similar in CI) |
| S0.12 | Re-run the backlog script (idempotent; picks up plan edits made during M0); close M0 | S0.03–S0.11 | all S/A issues exist with labels/milestones; re-run creates nothing |

### S0b — CI throughput (`M0b`)
From the CI analysis of 2026-12-26 (281 runs of `ci.yml`): 71% of a pull request's wall time is spent queued for one
of the 20 concurrent jobs; a run asks for 27 jobs and about 53 runner-minutes, and each sim VM job compiles
`skein-sim` itself. Taken up before S2's remaining tasks (§2).

| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S0.13 | Release dependency build runs the binaries' own `cargo build -p` commands: no `check --all-targets`, no `test --no-run`, no dependency compiled again by a binary | — | the `Compiling` lines of skeinctl, skein-sim and skein-static-mesh name only workspace crates; the release dependency build ≥ 40% shorter; `node-rust-packages` green |
| S0.14 | The reference node, sim-node, simhost and the eval tests' own systems on the flake's nixpkgs (`nixpkgs.pkgs`): one instance instead of one per evaluation | — | drvPaths of every check and host unchanged except `eval-disabled`'s report and simhost's manual; the eval tests' evaluation about halved (`NIX_SHOW_STATS`) |
| S0.15 | VM test defaults: no DHCP, no documentation, no VLAN (`nix/tests/vm/defaults.nix`, runNixOSTest's `defaults`) | — | every VM test green 3× locally; `multi-user.target` about 6 s earlier |
| S0.16 | `tools/ci.py`: dry runs of the checks themselves, slowest first, built by drvPath, each job's installables from `plan` | — | lower per-derivation evaluation times in the job summaries; a local build on a dirty tree evaluates once; `ruff` clean |
| S0.17 | The binaries' source without test-only files, snapshots, proptest regressions and the checks' configuration | S0.13 | the binaries' and sim-node's drvPaths unchanged when a `tests.rs`, a `.snap` or `clippy.toml` changes; `nix flake check` green |
| S0.18 | Development dependency build: `check` instead of `build`, which `cargo doc` reuses | S0.17 | the logs of the five Rust checks compile only workspace crates |
| S0.19 | Experiments evaluated for x86_64 only | — | `flake-outputs` evaluates no aarch64 VM test; `nix flake check` green |
| S0.20 | Narrower sources: `rust-fixtures` (its fixture files), `header-numbers` (`*.rs`), `cargo-deny` (manifests) | — | a docs-only change leaves their drvPaths unchanged; the checks green |
| S0.21 | ADR-162: fewer CI jobs per run, the simulator's inputs built once, runs sized to the change; amends ADR-106 | — | ADR merged; 12 §3, ADR-106's marker and the ADR index updated |
| S0.22 | CI job groups: `vm-platform` (one test at a time), `rust`, `checks` with the packages, one aarch64 job, DCO in `plan` (ADR-162) | S0.16, S0.21 | `nix run .#ci -- jobs` lists 16 build jobs; a fully uncached run passes; median runner-minutes per PR run −4 or more |
| S0.23 | `plan` builds skein-sim and the sim-node system before the matrix (ADR-162) | S0.22 | no VM job compiles skein-sim; runner-minutes per Rust PR run −8 or more; median critical path ≤ +30 s |
| S0.24 | Pushes to `main` run only the jobs with an uncached derivation (ADR-162) | S0.23 | a typical push runs `plan` and `gate` only; a push with uncached work builds it |
| S0.25 | Docs-only pull requests run only `checks` and `rust`: links, REUSE, formatting (ADR-162) | S0.24 | a docs-only pull request runs plan, checks, rust and gate; a `.nix` or `.rs` change runs every job |
| S0.26 | A Rust toolchain for crane and treefmt without rust-src and rust-analyzer, the same release (ADR-074) | S0.18 | ≥ 100 MiB less download per Rust job, or closed with the numbers |
| S0.27 | The advisories job without the full dev shell | S0.22 | the advisories job green without realising the dev shell, or closed with the numbers |
| S0.28 | Local loop: `rustdoc-codes` in the dev shell, the clippy hook's arguments as AGENTS.md's | — | switching between the hook and the AGENTS.md command re-checks nothing; the doc-codes run rebuilds no proc macro |

### S0c — Nix review (`M0c`)
From the Nix review of 2027-01-01 (ADR-221): one package scope per configuration, four repository checks dropped, a
reorganised `nix/`, eval tests on nix-unit, a generated options reference.

| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S0.29 | ADR-221: the Nix review's decisions (package wiring, dropped checks, layout, nix-unit, generated options reference, scenario TOML, shared kernel module builder); amends ADR-085, ADR-099, ADR-122 | — | ADR merged; markers on the amended ADRs; index row; 12 §2 and §5 rows |
| S0.30 | Drop `checks.workspace-deps`, `core-purity` and `test-code-placement` (cargo-deny's `[bans.workspace-dependencies]` instead of the first); `sim-node-closure` becomes a report (ADR-221) | S0.29 | a seeded local `serde = "1"` beside another crate's inherited one fails cargo-deny; `nix/lib/crates.nix` holds manifest rules only; AGENTS.md, 07 §6 and the crates' AGENTS.md name no dropped check; `nix flake check` green |
| S0.31 | Drop `checks.profile-data-sealed`; the seal alone refuses the data module's replacement outside `nix/tests/` (ADR-221, ADR-122) | S0.29 | `eval-profiles-readonly` green with every case, plus a host that disables the data module without defining the data; `profiles.json` unchanged |
| S0.32 | Nix layout: `nix/pkgs/rust/`, `nix/checks/`, `nix/tests/{eval,vm/lib,vm/experiments}/`, `nix/lib/profiles-l5.nix`, `nix/reports/`, with `git mv` (ADR-221) | S0.30, S0.31 | renames and path edits only; every package's, Rust check's and VM test's drvPath unchanged; other checks' reports unchanged; 07 §1 and AGENTS.md's map updated; moves in `.git-blame-ignore-revs` |
| S0.33 | `nix/pkgs/rust/` split by concern: build and packages, sources, cargo checks, policy checks, data lists | S0.32 | every package's and check's drvPath unchanged |
| S0.34 | One package scope per configuration (`nix/modules/packages.nix`); `modulePackage` options for batman-adv, cfg80211 and hwsim; `skein.simhost.package` defaults to skein-sim (ADR-221) | S0.32 | sim-node's, simhost's and the reference node's toplevel drvPaths unchanged; no module imports `nix/pkgs`; `node-rust-packages` also pins simhost's skein-sim; an eval case shows a host's `skein.batman.modulePackage` in `boot.extraModulePackages` |
| S0.35 | One builder for the in-tree kernel modules Skein patches (cfg80211, mac80211_hwsim), each with the guard against nixpkgs' kernel patches (ADR-221) | S0.32 | both `.ko` files bit-identical to before (shown); `header-numbers`, VM tests `kernel`, `wmediumd`, `simhost` green |
| S0.36 | Checks and experiments called through `lib.callPackageWith`; no `lib.makeOverridable (import …)` | S0.32 | every check's and experiment's drvPath unchanged; `experiments.sim-reboot.override { cycles = …; }` still works |
| S0.37 | A shared runNixOSTest module for the simulator's VM tests: simhost machine, defaults, size | S0.34, S0.36 | no VM test repeats the simhost block or sets `skein.simhost.package`; each changed machine drvPath listed with its cause; every sim VM test green |
| S0.38 | VM test scenarios from Nix attrsets with `pkgs.formats.toml` (ADR-221) | S0.37 | each scenario's `skein-sim check --links` output identical before and after (shown); every sim VM test and experiment green or evaluates |
| S0.39 | nix-unit for the eval tests, first `eval-options`: every failing case names its error (ADR-221) | S0.32 | every case kept; a seeded unrelated break fails the negative cases; evaluation time against the current (19 s in CI) in the PR; 07 §3 updated if an input is added |
| S0.40 | nix-unit: `eval-platforms`, `eval-disabled`, `eval-pending` and `eval-crates`; one shared `base` module | S0.39, S0.30 | every case kept, each negative with its message; the old harnesses gone |
| S0.41 | nix-unit: `eval-profiles-readonly`, each refusal by its message (risk:high) | S0.39, S0.31 | every case kept; each refused case matches the seal's, the read-only or the type's message |
| S0.42 | nix-unit: `regulatory-checks`' layers, `typeRejected` cases by their type error (risk:high) | S0.39 | the number of cases and the [Ax] ids per case unchanged (shown); `report.py` gone |
| S0.43 | The NixOS options reference generated by `nixosOptionsDoc` and checked; 07 §4 points to it (ADR-221) | S0.34 | the check fails on a changed description until `nix run .#update-fixtures`; every visible `skein.*` option has a description; 07 §4's block replaced |
| S0.44 | Small Nix items: `_class = "nixos"`, `lib.getExe`, `pending.nix` keyed by option path, `packageChecks` as a flake-parts option, nixf-diagnose | S0.32, S0.40 | importing `nixosModules.skein` into another module class fails with the class error; warnings' text unchanged; `nix fmt` clean with nixf-diagnose |
| S0.45 | VM tests found by `lib.packagesFromDirectoryRecursive`: a new test needs no edit in `checks.nix` | S0.36, S0.37 | the check names unchanged; a new test file appears in `checks` and `ci.jobs` |

### S1 — Platform modules, profiles, packages (`M1a`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S1.01 | NixOS module skeleton `skein.*` (07 §4): platform, node, mounting, profile, radios, network, qos, services, ssh; writes `/etc/skein/defaults.toml` | S0.12 | eval test builds a `sim-node` config |
| S1.02 | `profiles.nix`: `etsi` data (05 §2.1, §3) incl. `allowedPairs`, CAC, power, batman timers, mesh link settings; L5 `fcc`/`ham-us` data (05 §6) | S1.01 | eval tests read expected values |
| S1.03 | Nix assertions A1–A15 (05 §4) + negative eval tests (T8) | S1.02 | every invalid combo fails evaluation in a test |
| S1.04a | `skein-common::regulatory`: strict parser of `/etc/skein/profiles.json` (written by Nix) into typed profile data; no regulatory re-check at runtime (ADR-076); fixture kept equal to the Nix output | S1.03 | Rust tests parse the fixture to the values of 05; `checks.profiles-fixture` (now `rust-fixtures`, ADR-077) green |
| S1.04b | `skein-common::config`: `defaults.toml` + `node.toml` schema (node, mesh, radio sections typed; other sections raw until their tasks), merge, mesh passphrase file, node checks A1/A4/A6/A14, per-band verdict incl. unprovisioned and unreadable cases (ADR-076); property tests | S1.04a | T8 parity incl. A6 and node cases; property tests (merge; no band enabled from invalid input) |
| S1.05 | `chan-seq-v1` (ADR-060) in `skein-common` + golden vectors (mesh IDs → sequences) + uniformity test over many IDs | S0.06 | vectors stable; χ² uniformity test passes |
| S1.06 | Addressing/identity helpers: node ID suggestion `node-id-v1` (SoC UID / machine-id hash, ADR-079), deterministic MACs (04 §9), `10.73.N.x`, anycast IP, MAC→N decoding | S0.06 | unit tests incl. round-trip MAC↔N |
| S1.07 | TX power formula (05 §2.3, ADR-063 total semantics, B15 clamps, `maxConductedDbm` for L5) | S1.04b | table-driven tests per profile/mounting |
| S1.08 | `linux-skein` (latest stable) with config fragments: mac80211_hwsim, nftables bridge, sch_fq_codel, act_police, erofs, dm-verity, USB gadget, wave5/CSI-RX (for later), watchdog, PPS | S0.10 | kernel builds; `modinfo mac80211_hwsim` in VM test |
| S1.09 | batman-adv out-of-tree module package (pinned) loaded via NixOS; in-tree module shadowed (ADR-082) | S1.08 | VM test: `batctl -v` shows pinned version; the loaded module comes from `updates/` |
| S1.10 | wpa_supplicant 2.12.2 with the mesh patches: hostap backport `1e07a2ade`, OpenWrt 010/011/012/013/212/300/301/460/463/464 (ADR-063, ADR-084) | S0.04 | builds; patch list documented with sources and a provenance check; VM test: DFS mesh after CAC, HE40 mesh on 2.4 GHz, `mcast_rate`, `fixed_freq` |
| S1.11 | wmediumd Mininet-WiFi fork package (ADR-063), in the package scope (ADR-085) | S0.04, S1.16 | `wmediumd -h` in VM; wserver socket created; VM test: `SNR_UPDATE`, `ERRPROB_UPDATE` and `POSITION_UPDATE` each cut and restore a link through wmediumd |
| S1.12 | `platform/sim.nix` container node profile (lean: no dashboard by default, shared store); platform modules always imported, guarded by `mkIf` on `skein.platform` (ADR-085) | S1.01, S1.18, S1.20a | evaluates; closure size reported |
| S1.13 | CI: eval/assertion tests job + package builds in `ci.yml`; the aarch64 job builds the checks the flake lists for aarch64 except those needing KVM, not a hand-written list (ADR-085); close M1a | S1.03, S1.04a, S1.04b, S1.05–S1.12, S1.14–S1.19, S1.20a, S1.20b, S1.21 | CI green; a new aarch64 check runs without editing `ci.yml` |
| S1.14 | Nix lint: deadnix and statix (`repeated_keys` off) in treefmt, findings fixed; the Python of the `runCommand` checks moved to `.py` files and checked by ruff (the VM test scripts followed in #183) | S0.05 | `nix fmt` and `checks.formatting` clean; the moved checks give the same results |
| S1.15 | flake-parts: `flake.nix` keeps inputs, outputs move to `nix/flake/*.nix`; treefmt-nix and git-hooks.nix via their flake modules; hosts set `nixpkgs.hostPlatform` (ADR-085 item 6) | S1.14 | `nix flake show` lists the same outputs (formatter check renamed by treefmt-nix); `nix flake check` green |
| S1.16 | Package scope `nix/pkgs/default.nix` (linux-skein, batman-adv, batctl, wpa-supplicant, crates) used by the flake outputs, checks, VM tests and modules; VM tests read the kernel release from `nodes.machine` (ADR-085 item 7) | S1.15 | each package is wired in one place; `nix flake check` green with the same derivations |
| S1.17 | Enable options for the `linux-skein` and `batman-adv` NixOS modules, set by `skein.enable` (ADR-085 item 7) | S1.16 | eval test: importing `nixosModules.skein` with `skein.enable = false` leaves the kernel and kernel modules unchanged; VM tests `kernel`, `batman` green |
| S1.18 | Reference node for the eval tests and fixtures, separate from `sim-node` (ADR-085 item 8) | S1.15 | `eval-*`, `regulatory-checks`, `rust-fixtures` evaluate the reference node; fixtures unchanged |
| S1.19 | Read-only profile data: keyed data module in `profiles.nix`, tests replace it with `disabledModules`, check that the key is disabled only in `nix/tests/` (ADR-085 item 4) | S1.18 | eval test: a host definition of any `skein.profiles` field, `mkForce` included, fails evaluation; `regulatory-checks` green with unchanged cases; `profiles.json` unchanged |
| S1.20a | `skein.settings` mirrors `defaults.toml` (closed schema); the radio checks A6/A16, their cases and fixture use the `node.toml` key names (ADR-085 item 1) | S1.19 | `defaults.toml` unchanged as data; an unknown settings key fails evaluation (eval test); the Rust test reads the radio cases without a name mapping; T8/T28 checks green |
| S1.20b | `network.bridgeEth0` removed; typed image options (`nix/lib/types.nix`: WAN interface name, single-line SSH keys) (ADR-085 items 2–3) | S1.20a | invalid interface names and multi-line keys fail evaluation; setting `bridgeEth0` fails evaluation (eval test) |
| S1.21 | Warnings for options not implemented yet (`nix/lib/pending.nix`, the table of ADR-085 item 5); `services.*` descriptions name the task that adds each unit; `node.hostnamePrefix`, `network.subnet` and `network.serviceIp` removed (ADR-086) | S1.20b | the reference node evaluates without warnings; an eval test sets each listed option and finds its warning naming the task; the removed options no longer evaluate |

### S2 — Simulator (`M1b`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S2.01 | `simhost` NixOS VM (ADR-090): linux-skein, the pinned batman-adv, the patched hwsim (`channels=1`; skein-sim creates each scenario's radios), regdb country IT, the wmediumd unit skein-sim starts, container support | S1.13 | VM test `simhost`: with `skein.simhost.radios = 2N` `iw phy` lists 2N radios; wmediumd takes over the medium with the configuration written for it; a container starts from a system path |
| S2.02a | skein-sim testbed: radios and namespaces (ADR-090, ADR-093): per scenario node, two hwsim radios created over generic netlink (`channels=1`, no default interface, permanent address = the band's 04 §9 MAC, destroyed with skein-sim's socket) and moved into the node's network namespace, with an EUD veth (`usb0` ↔ `eth0` in the EUD namespace); `skein-sim run` (one run per simhost, leftovers cleaned, held for `duration_s` or until a signal, torn down) and `skein-sim clean` | S2.01, S2.05a | VM test `sim-testbed`: 3 node namespaces each hold exactly their 2 radios + EUD veth; nothing left after teardown; a second run starts from fresh radios |
| S2.02b | skein-sim: wmediumd per run (ADR-090): configuration written (stations: the 04 §9 MACs; one medium per band, #211), unit started before the radios and stopped at teardown | S2.02a | VM test `wmediumd`: with a medium per band a busy `mesh5` link doesn't slow a `mesh24` one, with one medium it does; `sim-testbed`: wmediumd runs with 2N stations |
| S2.02c | skein-sim: node containers (ADR-090, ADR-098): every node runs the one `sim-node` system (`container@skein-<N>`: `SYSTEM_PATH`, `PRIVATE_NETWORK`, `NETWORK_NAMESPACE_PATH`) with its own `/persist/skein/node.toml` (node ID, mounting; ADR-079, ADR-085) and the run's mesh passphrase; `sim-node` without DHCP; teardown | S2.02a | 3 containers each see exactly their 2 radios + EUD veth; a second run starts from fresh radios |
| S2.03 | Static mesh (temporary, in the `sim-node` system, no radiod; ADR-100): wpa_supplicant + batman + br0 from the node's `node.toml` (`skein-static-mesh`); addresses from `skein-common`, not a Nix copy (ADR-086); both bands; VM test `mesh-3` (S2.04's); node modules build the crates (ADR-099) | S2.02b, S2.02c | `mesh-3`: formation on both bands; with link 1–7 cut, multi-hop ping between EUD namespaces |
| S2.04 | NixOS VM test `mesh-3` in CI: skein-sim runs a 3-node scenario on a small simhost; done in S2.03 (ADR-100), whose radiod and `fast_repair` checks move to S3.04 and S5.03 | S2.03 | green in PR CI |
| S2.05a | `skein-sim`: scenario format, parser and validation (08 §2.4, ADR-091): header, bands, `[[nodes]]` and `[[groups]]` with one size (`node_count`, `--nodes`), settings in `node.toml`'s layout checked by the node's parser, `static`/`route` trajectories, chain/grid placements; `skein-sim check` | S0.06 | unit tests on example scenarios, at 5, 20 and 50 nodes where they scale; `skein-sim check` |
| S2.05b | `skein-sim` scenarios: `[[events]]` and `[[traffic]]`, every kind 08 §2.4 lists with its targets (ADR-092); targets are `[[nodes]]`; timelines checked (power, uplink, EUD, link and jammer states) and flows checked (EUDs, gateway, video source); `skein-sim check` prints them | S2.05a | unit tests on example scenarios; every refusal reported at its table |
| S2.06a | Mobility tracks and GeoJSON routes (ADR-103): every trajectory as timed waypoints with an exact position at any time; routes from one GeoJSON LineString, placed on the scenario's `geo_origin` (local tangent plane, WGS84), with `height_m`, stopping at their last point; `skein-sim check --links --at` | S2.05a | local frame checked against GeographicLib; `check --links --at` on a route |
| S2.06b | Random waypoint (`[[nodes]]` trajectories, `[[groups]]` mobility) and random placement, ported from Mininet-WiFi (ADR-103); random choices from `sim-rng-v1` (ADR-101) | S2.06a | deterministic tests with seeds |
| S2.07 | Propagation per band: log-distance + shadowing (placeholders 3.0/3.3, 6/8 dB), antenna gain, EIRP from profile → SNR per direction over 20 MHz (ADR-087) | S2.05a, S2.18 | unit tests vs hand calculations |
| S2.08 | wmediumd wserver client (`ONE_WAY_SNR_UPDATE`; the run's SNR mode answers `ERRPROB_UPDATE` and `POSITION_UPDATE` with "wrong mode") + runtime update loop at 10 Hz, changed links only; every link's SNR set before the containers boot (ADR-096), from S2.07's budget with each radio's `card_max` read over nl80211 (ADR-101, ADR-105) | S2.06a, S2.07, S2.18, S2.19, S2.20 | link appears/disappears in a 3-node VM run |
| S2.09a | Events on the testbed (ADR-092, ADR-107): link_cut/restore/degrade and jam_band in the medium at their time, with the strengths of `link_degrade` (`attenuation_db`) and `jam_band` (`interference_dbm`); radar (`dfs_simulate_radar` debugfs); eud_attach/detach; uplink_down/up/unreachable (placeholders until S6.01); each event logged | S2.08, S2.05b | each event observable in logs/metrics; VM test `sim-events` |
| S2.09b | A node's power events on the testbed: node_down/up, crash, reboot (ADR-107, ADR-108): off the air (links cut) and the node's namespace cleared, built and booted again, one turn per node | S2.09a | each event observable in logs/metrics; VM test `sim-power` |
| S2.10a | Traffic generators in skein-sim (ADR-110): flows with names and windows; the run's directory (`--out`, `run.toml`, a CSV per flow); EUD addresses 10.73.N.100/16 until S3.11; the kinds `probe` (50 pps, gap measurement) and `bulk` (TCP greedy or capped, UDP at a rate); the other kinds logged as placeholders | S2.02c, S2.05b | VM test `sim-traffic`: a link cut shows as a gap in the probe's rows; TCP and UDP bulk measured; a CSV per flow |
| S2.10b | Multicast flows (ADR-110, ADR-121): `cot` and `geochat` from EUDs with the scenario's sizes and rates, each EUD at a phase the seed draws, received by every EUD, `igmp = false` ones included (a packet socket, no join); `ptt`'s stand-in on the talkers' nodes at pttd's parameters (07 §7.1), the talkers taking turns, until A2 | S2.10a | VM test `sim-multicast`: each flow's rows per sender and receiver; RTP and RTCP on the wire; no IGMP from an `igmp = false` EUD |
| S2.10c | `tcp_tls` between EUDs (ADR-110, ADR-126): TLS 1.3 sessions at MTU 1500 (T25), each an RFC 9411 transaction of the scenario's period and size, on rustls with rind (skein-sim only), each session's outcome, times and segment size in its CSV; to the internet with S6.02 | S2.10a | VM test `sim-tls`: sessions complete across two hops, in full-size packets, with no batman-adv fragment |
| S2.11 | Metrics scraper: per node batman-adv originators and neighbours, nl80211 interfaces and stations over netlink → CSV (1 s), and the run's `events.csv` (ADR-111; the services' `/metrics` with the first service that serves them, #283) | S2.02c | CSV produced for a 3-node run |
| S2.12a | Airtime from wmediumd's frame records (ADR-112): Skein's wmediumd patch sends a record of each frame (start, each rate tried, ACK, first bytes); each frame's airtime by 802.11's TXTIME with its ACK; per band, node and category (beacon, peering, management, group and unicast data) each second, and each band's busy time | S2.10a | numbers match a hand-checked capture; VM test `sim-airtime` |
| S2.12b | Airtime by batman-adv's packets (ADR-112, ADR-113): data frames decrypted with each node's keys from mac80211's debugfs; ELP, ELP probes, OGM, floods, gossip, multicast, data → control-airtime % per band (REQ-NET-06), floods beside it | S2.12a | `sim-airtime`: each kind's frames and airtime, the timers' as their intervals give them; the control and flood shares |
| S2.13a | Assertions engine (ADR-092, ADR-127): the scenario's `[[assert]]` with k6 thresholds (nearest-rank percentiles); the metrics of the flows' files (delivered, delay, PDV, gaps, reroute after an event, throughput, TLS sessions) and of the airtime (control, flood, busy share per band); verdicts into the run's `report/asserts.csv` when it ends; `skein-sim assess`; exit 0 held, 1 an assert broken, 2 an error | S2.05b, S2.10c, S2.11, S2.12b | VM test `sim-traffic`: verdicts whose values the test works out from the files; a failing assert → exit 1 |
| S2.13b | The run's Markdown report (ADR-127, ADR-135): the verdicts, a plot of each assert over the run's time with its bounds and the events (plotters, SVG), what the run ran on (the flake revision from `nixos-version --json`, NixOS, the kernel, batman-adv and its `fast_repair`, one for every node), in the run's `report/`, which S2.17 copies to `sim/reports/<scenario>/<ts>/` | S2.13a | a run's report with its verdicts, plots and provenance; VM test `sim-traffic` |
| S2.13c | Routing metrics for asserts (ADR-127, ADR-133): from `metrics/originators.csv` and `events.csv`, formation (T1), each route's switch after a cut, a degradation or a node's loss (T3, T12), route changes per minute (T15) and loops (T12); selectors `node` and `originator` | S2.13a | each metric on hand-made files; VM test `sim-routes` |
| S2.13d | Link, channel and airtime-category metrics for asserts (ADR-133, ADR-134): peers, a band on a channel, its frequency and the Channel Move Time after a radar (T24), from `interfaces.csv`, `stations.csv` and `events.csv`; each band-second's frames and airtime of an airtime category, with batman-adv's fragments and the multicast copies in categories of their own (amending ADR-113; T25, T7, T11) | S2.13c | each metric on hand-made files; VM tests `sim-events` (radar), `sim-tls` (T25), `sim-airtime` (the categories) |
| S2.14a | Scenario library v1 (ADR-187): `sim/scenarios/`, sized by `--nodes`; the check `sim-scenarios` and the experiment `sim-library`; cold-start, typical, dense, grid-walk, degraded-not-dead (+ `-mesh24`), marginal-link, dfs-radar | S2.13a, S2.13c, S2.13d, S2.09b, S2.10b, S2.10c, S2.21, S2.22–S2.28, S2.29–S2.61 | `checks.sim-scenarios` green; each runs at 5 nodes in `sim-library`, results on the PR; 08 §2.5 updated |
| S2.14b | Member targets (ADR-195): events, flows and asserts on a named group's members, by place or by the run's draw, every member in a list of senders (amends ADR-092 item 2); chain-k (dual and `mesh24`, `sim/comparisons/chain-k.toml`, the experiment `sim-chain-k`, which replaces `sim-band-gain`; `mesh5` alone after #635) | S2.14a | ADR merged; format unit tests; chain-k pinned by `sim-scenarios` at 3–9 nodes and held at 5 in `sim-library`; `sim-chain-k`'s results on the PR |
| S2.14d | node-churn (ADR-201): `typical`'s grid without articulation point, drawn members restarting one at a time every 90 s (8 reboots of a quiet and a busy node, a crash and a shutdown back after 60 s), every EUD broadcasting, probes into the rebooting nodes; no case-B reboot (BLA on, #420); dense's CoT from every EUD (#762) | S2.14b | pinned by `sim-scenarios`; held at 5 nodes in `sim-library` |
| S2.14e | partition-merge (ADR-203): a barbell of two full-mesh bells joined through two fixed relays, the bar cut for 420 s (past the 400-s originator purge), then restored; a probe each way; the merge measured in RFC 6412/6413's terms (#763) | S2.14b | pinned by `sim-scenarios`; held at 5 nodes in `sim-library` |
| S2.14c | Gray link in wmediumd (ADR-204): where the drop lives, decided; Skein's patch 0011, a one-way gray update after which every try of a link's unicast data frames is lost, never acknowledged, while its broadcasts, unicast management and control frames pass (#685) | S2.14a | ADR merged; `vm-wmediumd` green with the gray link |
| S2.14f | The `link_gray` event (ADR-204): its format, refusals over every link state, played form and `--links` output; skein-sim sends the gray flag over the wserver socket (#809) | S2.14c | format unit tests over every state and change; `vm-sim-events`: ping fails across a gray link while the station, batman-adv's neighbour and a broadcast flow stay, and works after the restore |
| S2.14g | Scenario library: `gray-zone` and `gray-zone-mesh24` (ADR-213), the diamond's link on node 1's route gray for 5 min (120–420 s of 480 s), then restored; `route_switch_s` follows `link_gray` (amends ADR-133) (#810) | S2.14f | pinned by `sim-scenarios`; held at 5 nodes in `sim-library` |
| S2.15a | Scale & memory, measured (ADR-223): each node container's memory from its cgroup and simhost's each second (`metrics/memory.csv`, `metrics/simhost.csv`), the setup's and each container's boot time in `run.toml`; the experiment `sim-scale`, the untrimmed node's baseline at 5 and 20 nodes in the nightly runner's vCPUs and budget (#41) | S2.14a | unit tests on recorded cgroup files; `vm-sim-power`: every node's rows, none while a node is off, the boots as logged; `sim-scale`'s report at 5 and 20 nodes on the PR |
| S2.15b | Lean sim node: what no test sees dropped (documentation, default packages, an uncapped journal, systemd-oomd, logrotate), each trim measured; the nightly's simhost size from the measured peak, within 12 GB (#850) | S2.15a | each trim's closure and memory at 20 nodes; 20 nodes fit the nightly's VM size |
| S2.15c | Container boots at 50 nodes against the template's 1-minute start timeout (ADR-098), batched if the slowest takes over half of it; the local 50-node run documented under `sim/reports/` (#851) | S2.15b | the 50-node report committed; the slowest boot at most half the minute |
| S2.16 | Nightly workflow (20 nodes) + weekly "next kernel" build job | S2.15b, S2.13b | nightly green; artefacts uploaded |
| S2.17 | `nix run .#sim` UX + docs (`docs/sim.md`); close M1b | S2.16, S2.15c | docs reviewed; 50-node local report attached |
| S2.18 | wmediumd patch: one-way SNR update (`ONE_WAY_SNR_UPDATE`); ADR-087 | S1.11 | VM test `wmediumd`: a one-way update cuts only that direction; `SNR_UPDATE` still sets both |
| S2.19 | wmediumd patch: HT/VHT rates (error probability and airtime per MCS from `HWSIM_ATTR_TX_INFO_FLAGS`, SNR over 20 MHz, legacy receive rate); unicast management frames follow the link (#205); zeroed stations (#209) (ADR-087, ADR-088, ADR-089) | S2.18, S2.20 | VM test in the 04 §4.1 SAE meshes: rate control settles at the model's best rates, up to 2-stream HT MCS 15 and 4-stream VHT MCS 9; no management frames cross a cut link; the rate model matches an independent reference (unit test) |
| S2.20 | Simulator-only `mac80211_hwsim` with Skein's patch reporting A-MPDU tx status, out of tree in `updates/`, `skein.hwsim.enable` (ADR-088) | S1.11 | VM test `wmediumd`: the patched module is loaded; rate control learns under a Block Ack session through wmediumd and on hwsim's own medium |
| S2.21 | Skein's cfg80211: DFS state shared only within a network namespace, out of tree in `updates/` with linux-skein (ADR-109) | S2.09b | VM tests `kernel` and `simhost`: the loaded cfg80211 is from `updates/`; `wpa-supplicant`: a radar on one node's `mesh5` makes the channel unavailable on its other radio, not on the other node's; `sim-events`: the neighbour does not detect the radar; `sim-power`: a node's new `mesh5` joins after a CAC of its own |
| S2.22 | Docs: the mesh is one IP link: RFC 4903/5889, prior art (L2 vs L3), amends ADR-051 (ADR-137) | — | ADR, index row and ADR-051 marker; 04 §3/§7/§17 and 11 cite it; links and REUSE checks green |
| S2.23 | Decide: IPv4-only on the mesh and the EUD link, with a dual-stack sketch; amends ADR-022/042/100 (ADR-180) | S2.22 | ADR merged with D1–D8; 04 §7 ruleset loads with nft 1.1; only ADR-42's original text names an MLD querier |
| S2.24 | Sim nodes emit no IPv6: the static mesh disables IPv6 on `mesh24`/`mesh5`/`bat0`/`br0`/`usb0` (ADR-180) | S2.23 | VM `mesh-3` and `sim-airtime` green; `sim-airtime` shows 0 `non-batman` frames |
| S2.25 | VM test `sim-multicast`: batman-adv's multicast envelope across a relay, its size limit to the byte at two destinations and the capability switch-off (ADR-171) | S2.10b, #289 | VM `sim-multicast` green with (a)–(d) asserted and (e) logged; 08 §4 row updated |
| S2.26 | Simulator: gossip's envelope in categories of its own, `gossip` (the multicast packet type), `gossip-copy` and `gossip-flood`, all control; amends ADR-113/134 (ADR-172) | S2.13d, #289 | new unit cases; `sim-airtime` green with both new categories pinned; `control_pct` unchanged on the same records |
| S2.27 | skein-sim: a `broadcast` flow kind from EUDs, received per node; amends ADR-092/110/121 (ADR-140) | S2.10b | `cargo nextest` incl. `skein-sim check` refusals; VM `sim-multicast`: rows per sender and receiver, `delivered` assert holds |
| S2.28 | Experiment `sim-bcast-restart`: a rebooted node's broadcasts vs its peers' seqno window and BLA (evidence for T36) | S2.09b | experiment builds and runs; `cycles.csv` one row per cycle; outcome table posted on the issue |
| S2.29 | Small copies after ADR-138: the address length, sysfs wiphy path, 1448 and assert-name limit defined once; CCMP blocks with array patterns; the rate lists from `VariantArray` | — | one definition of each value; CCMP vector and TXTIME tests unchanged |
| S2.30 | Shared test helpers in skein-common and skein-sim-model `test-util` (`node`, `secs`, `mac`, `image`, `Scenario::from_text`); `tempfile` in skein-common's tests | — | one definition of each helper; same test count |
| S2.31 | skein-sim test scaffolding: one CLI runner for the integration tests, one session `drive`, every call recorder on `CallLog` | S2.30 | same test count; `cargo nextest run -p skein-sim` |
| S2.32 | `hex` for every hex decoder (MAC, machine ID, temporal keys, tests); on skein-common's list (ADR-081) | — | MAC, machine-id, CCMP and genl tests unchanged; `crate-deps`, `workspace-deps`, `cargo deny` green |
| S2.33 | Newtype macros `ranged!` and `word_name!` in skein-common; `NodeId`, `Channel24`/`Channel5` on `ranged!` (undone by #556: newtypes written out with std) | — | error texts unchanged; `cargo-doctest-codes` green |
| S2.34 | skein-sim-model's newtypes on the macros: bounded integers, word-list names, `lerp` in `real!`, the second types; `Threshold` through `serde(try_from)` (the macros undone by #556) | S2.33 | scenario tests unchanged; `skein-sim check` output unchanged |
| S2.35 | `getters!` for plain field getters (const, `#[must_use]`, docs); skein-common's getters on it (undone by #553: getters written out again) | S2.33 | doc item list unchanged; no public API change |
| S2.36 | skein-sim-model's and skein-sim's plain getters on `getters!` (not done: #553 removed `getters!`) | S2.35 | doc item list unchanged |
| S2.37 | skein-sim-model: each metric's facts in one table; the checks share the window, name and mobility helpers | S2.34 | problems in the same order and texts; `skein-sim check` output unchanged |
| S2.38 | skein-sim-model verdicts: helpers written once; integer counts to `f64` exact to 2^53 (not capped at 2^32) | S2.37 | a count above 2^32 converts exactly; verdict tests and `assess` unchanged otherwise |
| S2.39 | skein-sim CSV headers from the record structs (`columns::<T>()`), not the ten `*_COLUMNS` arrays | — | one golden header per file; a reordered field moves its header; VM `sim-traffic`, `sim-airtime` green |
| S2.40 | skein-sim: one fixed-point decimal type for CSV values; `millis`/`micros`, `Rows` and `start` once | S2.39 | golden row bytes unchanged; VM `sim-traffic`, `sim-airtime` green |
| S2.41 | skein-sim traffic: the schedule, send, receive and accept loops written once | — | traffic unit tests unchanged; VM `sim-traffic`, `sim-multicast`, `sim-tls` green |
| S2.42 | `ErrorChain` in skein-common, one error-logging helper; `BandVerdict::label`; one run-ending type | — | `run.toml`, report and CLI texts unchanged |
| S2.43 | `skein-sim check`'s printout into the library (`Display for Trajectory`); provenance facts as one table; event journal lines from their rows; one poisoned-lock helper | S2.42 | `check` printout unchanged; VM `sim-events` green |
| S2.44 | skein-sim's file helpers once (non-empty dir, create-new, remove-if-there, list-or-empty, atomic replace, blocking) | — | output/container/netns/medium tests unchanged; VM `sim-testbed`, `wmediumd` green |
| S2.45 | Generic netlink codec on netlink-packet-core (`DefaultNla`, `parse_*`); `Malformed` keeps its `DecodeError` | — | recorded-bytes tests unchanged; VM `sim-testbed`, `mesh-3` green |
| S2.46 | Decide: tokio-util for task supervision and cancellation (ADR-157, provisional) | — | ADR merged with the recorder runtime's shape; 07 §6.2 lists tokio-util |
| S2.47 | tokio-util: netlink connection tasks aborted on drop; `MediumWatch` on `CancellationToken` | S2.46 | an early error drops the connection task; VM `sim-testbed`, `sim-events`, `sim-power` green |
| S2.48 | tokio-util: recorder supervision on `CancellationToken` and `JoinHandle`s; one `RecorderError<E>` | S2.47 | recorder behaviour tests (incl. #374); VM `sim-traffic`, `sim-airtime`, `sim-tls`, `mesh-3` green |
| S2.49 | wmediumd's frame records, wserver's messages and the datagram and RTP headers as zerocopy structs, as ADR-138 does for Ethernet, IPv4 and UDP | — | record/datagram/wserver/multicast tests unchanged; layouts asserted; `header-numbers` green; VM `sim-airtime`, `wmediumd` green |
| S2.50 | `derive_more` `Display` in skein-sim, if it passes ADR-081's cost test | S2.43 | adopted with the same texts, or closed with the vetting numbers |
| S2.51 | `insta` snapshots for long rendered output (report, static mesh files, `check` printouts) | S2.31 | `nix flake check` fails on an edited snapshot; `reuse lint` green |
| S2.52 | `rstest` for table tests: the `AGENTS.md` convention; skein-common's and skein-static-mesh's tables | S2.30 | every case kept as a named `#[case]`; `nix flake check` green |
| S2.53 | `rstest`: skein-sim-model's table tests | S2.52, S2.38 | every case kept; `cargo nextest run -p skein-sim-model` |
| S2.54 | `rstest`: skein-sim airtime's table tests | S2.53, S2.49 | every case kept |
| S2.55 | `rstest`: skein-sim's other table tests | S2.54, S2.48 | every case kept; `nix flake check` green |
| S2.56 | Decide: frequencies, signal levels and rates in the simulator's records as unit types | S2.40 | decision; CSV bytes unchanged; VM `mesh-3`, `sim-airtime` green |
| S2.57 | Decide: `events.csv` written without its writer thread (ADR-108 item 7, ADR-111 item 8) | S2.48 | decision with tick-jitter numbers; `events.csv` bytes unchanged; VM `sim-events` green |
| S2.58 | Decide: `config/files.rs` lists the seven service sections once and merges without a field-by-field copy | — | decision; config tests unchanged |
| S2.59 | Decide: `Mesh24Plan`/`Mesh5Plan` as one generic plan | S2.35 | decision; verdict table and `compile_fail` doc test hold; VM `mesh-3` green |
| S2.60 | Decide: the profile's band types share their limits and DFS (risk:high) | S2.59 | decision; regulatory, profile and TX power tests unchanged |
| S2.61 | Decide: one set of transport failure labels for TCP flows and TLS sessions | S2.41 | decision; stream/session CSV texts unchanged; VM `sim-traffic`, `sim-tls` green |

### S3 — Networking core: `skein-radiod` (`M1c`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S3.01 | `skein-runtime` crate (ADR-075): task supervision and shutdown (tokio-util, ADR-157), watchdog gating (07 §8.1), journald logging; the release `panic` strategy, with its supervision (#312, ADR-206); its Unix-socket HTTP and Prometheus are S3.01l, radiod's core and shell S3.01j and S3.01m | S3.01j | unit tests on a paused clock (supervision, shutdown, watchdog gating); its `crate-deps` list has no netlink, zbus or GStreamer |
| S3.01b | radiod applies the node identity: transient hostname `skein-<N>` (`skein` while unprovisioned) from `skein_common::identity` (`HOSTNAME_PREFIX`, `NodeId::hostname()`), set at config load and on a node ID change; `/etc/hostname` never written (ADR-086) | S3.01m | VM: hostname `skein` before provisioning, `skein-N` after, follows a node ID change without reboot |
| S3.01c | Record the owner's decisions of 2026-12-30 on code structure: daemons as a pure core and a thin shell (ADR-175), crate layers and each binary built from its own crates (ADR-176), in-process tests of several cores in stages (ADR-181) | S2.17 | ADRs merged; AGENTS.md "Rust" (core/shell rule, where port traits live, clock reads, a short `AGENTS.md` per new crate), Conventions (layers, test-only names) and Test levels; 08 §1; ADR-075 and ADR-114 marked |
| S3.01d | Record the owner's crate decisions of 2026-12-30: `skein-api` (ADR-177), `skein-netlink` on rust-netlink and skein-common's `radio` module (ADR-178), skein-sim as a testbed library and a binary (ADR-179) | S3.01c | ADRs merged; 07 §6.1–§6.3 and 03 §3 say rust-netlink; ADR-075, ADR-093, ADR-111 and ADR-114 marked; S2.33, S2.35 and S2.36 note the macros' removal (#553, #556) |
| S3.01e | Nix: each binary built from its own crates (the other members as manifests with empty targets, `--locked` kept), `fakes/`, `fake_net.rs`, `recorded.rs` and `test_support.rs` out of the binaries' source, `test-util` only from dev-dependencies (ADR-176; no crate layers, ADR-188) | S3.01d | after a skein-sim-only edit the skein-static-mesh and skeinctl drvPaths are unchanged (shown in the PR); an edit to `testbed/fakes/*.rs` rebuilds no package; `test-util` in normal dependencies fails a check |
| S3.01f | Clock reads checked: root `clippy.toml` `disallowed-methods` for `std::time::Instant::now`, `SystemTime::now` and `jiff::Timestamp::now`; the wall-clock reads only in `main` and the session; `cargo nextest run -p <crate>` as AGENTS.md's inner loop (ADR-175) | S3.01e | clippy green; a seeded `std::time::Instant::now()` fails clippy; `run.toml` bytes unchanged |
| S3.01g | Decide: who writes `node.toml` and the passphrase file, and what `POST /apply` carries: radiod (05 §5.3, 07 §7, S7.07) or the dashboard (03 §6.6, ADR-076) (ADR-182) | S3.01f | ADR merged; 03 §6.6, 05 §5.3, 07 §7 and S7.07 agree |
| S3.01h | `skein-api`: radiod's `/status`, `/state` and `/apply` bodies (ADR-177; `/apply` as ADR-182 says), its dependency list, golden JSON | S3.01g | `crate-deps` lists it; golden JSON tests; `cargo tree -p skein-api` has no tokio |
| S3.01i | Decide: what makes radiod observe and plan again: kernel and wpa_supplicant events, a netlink overrun, driver reloads, a periodic resync with its interval, or none (05 §5.2) (ADR-183) | S3.01h | ADR merged with the triggers, and any interval with its source; 05 §5.2 updated |
| S3.01j | `skein-radio-core`: owned desired and observed state, `plan(&Desired, &Observed, now) -> Plan` with reasons, ADR-183's triggers, its dependency list (ADR-175) | S3.01i | decision-vector tests: a mounting change touches `mesh5` only, an antenna change only that band's TX power, a changed passphrase is seen; `cargo tree -p skein-radio-core` has no tokio |
| S3.01k | Decide: the daemons' Unix-socket HTTP stack (axum or hyper alone; prometheus-client; ADR-081 item 4: a framework needs an ADR) and its client's retry and backoff (07 §7: "retry with backoff") (ADR-184) | S3.01 | ADR merged with the stack's ADR-081 vetting and the backoff's values and their sources; 07 §6.2 and §7 updated |
| S3.01l | skein-runtime: Unix-socket HTTP server and client on ADR-184's stack, with its retry and backoff (ADR-207); Prometheus helpers; the features `server` and `client` (ADR-206); bodies capped at `BODY_LIMIT` on both ends (ADR-215); its SSE client is S3.01v | S3.01k, S3.01, S3.01h | a round trip over a Unix socket in a test; backoff on a paused clock |
| S3.01m | skein-radiod shell on skein-radio-core: config load, reconcile loop without kernel writes, the read-only API on skein-api (`/status`, `/state`, `/metrics`), `sd_notify` + `WatchdogSec`, the unit and its VM test; radiod joins `binaryNames`; `POST /apply` and `PUT /passphrase` are S3.01w and S3.01x | S3.01l, S3.01q, S3.01r, S3.01s, S3.04d | service starts in VM; its unit reads within S3.04d's bound (ADR-208); the shell uses skein-api's conversions (ADR-198); one `watch` snapshot per load and step; the retry rate of a band that fails on every trigger measured; its `/status` matches skein-api's golden JSON; a radiod-only edit leaves skein-sim's drvPath unchanged |
| S3.01n | Clock reads checked, part 2: std's `Instant::elapsed` and `SystemTime::elapsed` and rustix's `clock_gettime` in `clippy.toml`'s `disallowed-methods`; the airtime recorder's read of wmediumd's `CLOCK_MONOTONIC` under an `#[expect]` (ADR-175) | S3.01f | clippy green; a seeded call of each fails clippy |
| S3.01o | TX power proof sealed: `tx_power::ceiling` takes the profile's `BandLimits` (`PowerLimits::new` crate-private; a `testing::below_minimum` for other crates' tests); band, limits, rules and the mounting proof tied by a sealed `BandRules` trait; proof constructors private to their module; `ChannelSelection` consulted; the regulatory fallbacks (`i32::MAX`, `"??"`, a saturating channel) stated invariants (05 §2.3, ADR-076) | S3.01j | `compile_fail` doc tests, codes checked, for a ceiling, a `Ground` and a cross-band plan built outside the validator; the L5 reference tables unchanged; owner decision referenced (risk:high) |
| S3.01p | skein-radio-core: the run report built only from the plan it ran (`Plan::ran`, `BandAction` built only by the planner, `Ran` with private fields); no catch-all arms over `Applied`; one command per `Step`; a `Bands` enum; the TX power inside the running verdict; `made_at` dropped; the public surface narrowed; test constructors in `testing` (ADR-175) | S3.01o | `compile_fail,E0639` and `E0451` doc tests; a failed `SetTxPower` cannot be recorded as done (test); snapshots unchanged |
| S3.01q | skein-api: `/state`'s last plan carries skein-radio-core's own action and reason enums per band, skein-api depending on skein-radio-core, `Label` retired, the golden files regenerated from a real core run (ADR-177, ADR-198; supersedes #687's shape) | S3.01p, S3.16j | skein-api converts every core variant with an exhaustive match in its `From` impls; the golden files round-trip |
| S3.01r | Decide: a restarted radiod adopts the bands it finds running, or stops and starts them as skein-radio-core does today (ADR-186's premise, mesh5's CAC, T27's recovery limits) | S3.01p | ADR merged; skein-radio-core's rule for a band it has no record of follows it (ADR-191: a band the shell adopted is recorded as started) |
| S3.01s | Decide: radiod's unit commands and `WatchdogSec`: a bound below it, the units' own timeouts, or the watchdog pinged from another task (07 §8.1, ADR-175 item 5, ADR-186) | S3.04c | ADR merged; skein-systemd's job wait and D-Bus calls take a bound and fail with its timeout (ADR-192); the units' timeouts follow in S3.04 |
| S3.01t | Order and purity checked: `clippy.toml` `disallowed-methods` for `std::thread::sleep` and the hash maps' iteration, `clippy::iter_over_hash_type`; `deny.toml` `multiple-versions = "deny"` with a reason per skipped duplicate; a Nix check that no `skein-*-core` uses `std::fs`, `std::net`, `std::thread`, `std::process` or `std::env` (ADR-175) | S3.01n | each seeded violation fails its check |
| S3.01u | Lints widened: clippy `avoid-breaking-exported-api = false` and `check-private-items = true`; rustc `unused_qualifications`, `elided_lifetimes_in_paths`, `unnameable_types`, `redundant_lifetimes`, `unused_lifetimes`, `let_underscore_drop`; their findings fixed | S3.16i | the clippy and doc checks green with warnings denied |
| S3.01v | skein-runtime's SSE client, before its first consumer (split from S3.01l, #658; ADR-184 item 4) | S3.01l | on a paused clock, a subscription reconnects with ADR-184's backoff, reset when the stream's headers arrive, and the consumer reads the snapshot before the stream after each reconnect; its parser reads every event skein-runtime's server writes; no task left after the stop (ADR-206) |
| S3.01w | radiod `POST /apply`: the whole draft `node.toml`, `If-Match` against `/state`'s `ETag` as skein-http's `Precondition` (ADR-214, ADR-222), radiod the only writer of the file, the assessment as the reply (ADR-182 items 1, 2, 4, 5; split from S3.01m, #659) | S3.01m | the status of a draft that does not parse and of a POST without a precondition decided first (docs/plan give none); the body limit `BODY_LIMIT` (ADR-215); 412 for a stale revision; an unparsable draft refused and the file untouched; the replies equal skein-api's `apply-*` golden JSON; after a write `/state` has the new revision and the core plans again |
| S3.01x | radiod `PUT /passphrase`: the body read into a `Zeroizing` buffer sized from `Content-Length`, at most 63 bytes, and written to a file only radiod and gossipd read (ADR-182 item 3, ADR-076 item 3, ADR-115; split from S3.01m, #659) | S3.01m | no serde type holds the secret on either end; a body over 63 bytes refused; the file's owner and mode tested; hyper's own buffers, which `Zeroizing` does not cover, recorded as an ADR-115 limit; owner decision referenced (risk:high) |
| S3.02 | nl80211 layer on `skein-netlink` (rust-netlink: wl-nl80211, ADR-093, ADR-168): phy discovery, mesh-point interface create, channel/width, txpower (S1.07), coverage class (max of bands), `mesh_nolearn`; every mesh point it creates, also after a driver reload, gets `disable_ipv6` = 1 before it comes up (ADR-180); IPv6 off, the coverage class and `mesh_nolearn` as skein-radio-core's actions (ADR-210) | S3.02d, S3.02m, S3.01m, S3.03, S3.04d | VM test on hwsim: interfaces configured as expected; skein-radio-core plans `ipv6-off`, `set-coverage-class` (none on hwsim) and `set-mesh-nolearn` with their reasons, in ADR-210's order, shown in `/state`, the start and its TX power a trigger after `ipv6-off` (ADR-180 item 9, ADR-193 item 2); the Nix assertion A18 refuses a profile distance above 114 750 m (owner decision referenced, risk:high); nl80211 requests within S3.04d's bound (ADR-208); the retry rate of a band that fails on every trigger measured again with its event sources (ADR-189); `mesh24`/`mesh5` have `disable_ipv6` = 1 and no IPv6 address; doc tests (`compile_fail`, codes checked): skein-radio-core plans no link-up or enslaving without the proof that IPv6 is off (ADR-180 item 9) |
| S3.02a | skein-sim: the netlink modules sealed: `PortError` split by family, one netlink `Connection`, simulator types out of genl, batman and nl80211 (the `ports` cycles: S3.02i–S3.02k) | S3.01b | recorded-bytes tests unchanged; VM `sim-testbed` and `mesh-3` green; the sealed modules import nothing of the testbed but each other (shown in the PR) |
| S3.02b | skein-common's `radio` module: Band, PerBand, Mounting, Khz and the channel types out of `regulatory`; Width, Signal, Bitrate, Throughput and the peer link state from skein-sim and skein-sim-model; the 04 §9 groups and ports from skein-sim (ADR-178) | S3.02a | tests unchanged; no new dependency of skein-common; types moved only, no limit or rule changed |
| S3.02c | `skein-netlink`: the sealed modules moved with `git mv`, re-export shims in skein-sim, its dependency list, the recorded-bytes helpers behind `test-util` (ADR-178) | S3.02b, S3.02i, S3.02j, S3.02k, S3.02p, S3.16h | `header-numbers` green; the recorded tests run in skein-netlink; the simulator's VM tests green; `cargo tree -p skein-netlink` has no zbus, rustls or plotters; `cargo tree -e normal -p skein-netlink` has no sha2, chacha20, toml, serde_json or zeroize |
| S3.02d | skein-netlink narrowed: call sites on `skein_netlink::` paths, the shims removed, its `pub` surface reviewed, the move in `.git-blame-ignore-revs` | S3.02c | no shim left; `cargo doc` green |
| S3.02e | skein-sim as `skein-sim-testbed` (library) and `skein-sim` (binary: `main.rs`, the commands, the report and the comparisons); its integration tests one binary (ADR-179) | S3.02d | the package, the binary, `nix run .#sim`, the experiments and the VM tests unchanged; no clap, anyhow or plotters in skein-sim-testbed; incremental timings in the PR |
| S3.02f | skein-sim's recorders on skein-runtime's supervision (`Task` with `spawn_on`, ADR-206 item 4); the `events` ⇄ `recorder` cycle broken; recorder failure kinds in `run.toml`; each file's format (written and read) in `output::files`, rows routed to their file by type, one strict reader of `events.csv`, a recorder started by value, `run.toml`'s ending and failure kind as types | S3.02e | recorder tests (with #374's) unchanged; VM `sim-traffic`, `sim-airtime` and `sim-events` green |
| S3.02g | skein-sim-model: the `AirtimeCategory` and `Window` cycles broken; unused `pub` narrowed (ADR-114 item 5); `Files::add`, `rebuilt` and `sized` moved into the model (ADR-114 item 6) | S3.02f | `check` printout and verdict tests unchanged |
| S3.02h | skein-sim's airtime: the key lookup without I/O (it returns a request to read a radio's keys), the accounting synchronous | S3.02g | airtime tests unchanged; VM `sim-airtime` green |
| S3.02i | skein-sim: the `ports` ↔ `announce` cycle broken: the `Announcements` trait and the `Announced` enum in `announce.rs` (split from S3.02a) | S3.02a | neither module imports the other but through the port (shown in the PR); tests unchanged |
| S3.02j | skein-sim: the `ports` ↔ `traffic` cycle broken: the flow sockets (`Sockets`, `Datagram`, `Group`, `Connection`, `Listener`) in `traffic`, with an error of their own in place of `PortError::FlowSocket` (split from S3.02a) | S3.02a, S3.01f | the pair's imports one-way (shown in the PR); tests unchanged; VM `sim-traffic` green |
| S3.02k | skein-sim: the `ports` ↔ `netns` cycle broken: `NetnsFd`, `Placed`, `PlacedVeth`, `InNetns` and `Misplaced` beside the namespaces port, `NetnsFiles` still the only maker of a `NetnsFd` (split from S3.02a) | S3.02a | the pair's imports one-way (shown in the PR); tests unchanged; VM `sim-testbed` green |
| S3.02l | skein-sim-model: unused `pub` methods and fields narrowed, as S3.02g narrowed its top-level items (e.g. `Bound::comparison`, `Threshold::comparison`) | S3.02g | each item's new visibility, or why it stays `pub`, listed in the PR; `check` printout and verdict tests unchanged |
| S3.02m | Decide: radiod sets and reads back a band's TX power before the band joins its mesh, or after it as 05 §5.2 steps 5–6 order it today, so that no band transmits above its limit at the driver's default power (05 §2.3) | S3.02d | ADR merged with the order and the driver behaviour it rests on; 05 §5.2 amended if the order changes (owner decision, risk:high); skein-radio-core plans the TX power before the start (ADR-193) |
| S3.02n | skein-sim-model: a route position of fewer than two numbers refused (geojson checks only a Point's), and the comparison's estimate guards the pairs it computes on | S3.02g | cases `[[0],[1,1]]` and `[[0,0],[]]` refused with a route error; fewer than two valued pairs give no data, not a panic |
| S3.02o | skein-sim: a radio without its card's TX power cap, or a link without a budget, fails the setup instead of running on a default (`CardMax::Unknown`, `TxPowerAtRunTime`) | S3.02a | a seeded missing card fails reading the card maxima; no `TxPowerAtRunTime` row reaches the air |
| S3.02p | skein-sim netlink boundary typed before the move: interface indexes as `IfIndex`, kernel refusals as `Errno`, dumps tied to their parsers, `card_max` with its reasons, `Opened` given the runtime (ADR-178) | S3.02i, S3.02j, S3.02k | no bare `u32` interface index, wiphy or fd in the sealed set's signatures; the recorded tests unchanged |
| S3.02q | Test code out of production files: inline `mod tests` blocks into `tests.rs`, test-gated helpers into `testing.rs` (`Scenario::from_text` included), and a Nix check of where test code sits (ADR-176) | S3.16h | the check green; a test-only edit changes no binary's drvPath |
| S3.02r | skein-sim: the run directory as states (`NewRun` → `StartedRun` → `EndedRun`), `run.toml`'s record parsed once with `serde(try_from)`, the recorders handed only their measurement paths, `testing::ended_run` for fixtures (ADR-105, ADR-111) | S3.02f | the fixtures come from `testing::ended_run`; `run.toml`'s bytes as S3.02f decides |
| S3.02s | skein-sim-model typing: aggregations and samples by the metric's nature, `Estimate` and `Inequality` as enums, a played event by what it acted on, one check collector with no `unreachable!`, `NonEmpty`/`FlowIndex`/`PositiveSeconds` kept in the API, the default run computed once, a proof that asserts fit the run (ADR-114) | S3.02l | the `check` printout and the verdict tests unchanged; `clippy::unreachable` on for the crate |
| S3.02t | skein-sim traffic: jobs keep the model's types (`Directed`, sizes, non-empty talkers, `Talkgroup`), a typed header slot, the PTT datagram as a zerocopy layout, deadlines as an enum with `Never`, a checked schedule | S3.02s | a PTT payload too small for the flow header fails to compile; the traffic tests unchanged |
| S3.02u | skein-sim airtime: one pure `AirtimeCore` (record, answer, tick, stop, status) driven by the loop, with octets, run seconds, addressing and key holders as types, before S3.15a (ADR-112, ADR-175) | S3.02h | file formats unchanged; the tests drive the core; the TXTIME cross-check runs on recorded frames |
| S3.02v | skein-sim testbed: the setup ledger per node, errors per port family, the `Units` port split per consumer, an exclusive run lock (ADR-093, ADR-175) | S3.02i, S3.02j, S3.02k | `NotInTheTestbed` unrepresentable; tests unchanged |
| S3.03 | Driver quirk modules, a closed enum of const descriptors: `hwsim`, `mt7915e` (stub), `mt7996e` (stub), `ath12k` (stub) (ADR-063, ADR-211) | S3.03a, S3.02h, S3.01m | quirk-module unit tests; hwsim quirk used in sim; it refuses a reload with `radios-owned-by-simulator` and leaves radar to the scenario; the descriptors a sealed module of radiod's shell; `skein.radios.wifi.card = "hwsim"` from `platform/sim.nix`, its `pending.nix` row removed (ADR-185); the card passed as `--card`, with the two hwsim assertions; a field for which docs/plan give no value reads `Unverified`, and an `Unverified` TX power path fails `SetTxPower` with `tx-power-path-unverified`, mt7915e's until V-REG-19; mt7996e's coverage class `Unverified`; the stubs refuse a reload with `reload-not-implemented` (ADR-211; risk:high) |
| S3.03a | Decide: the hwsim quirk module (radar injection; a driver reload while skein-sim's socket owns the radios, ADR-093) and where the quirk descriptors live so linkd reaches them by S4.09 (ADR-185) | S3.02h | ADR merged; S3.03 and S4.09 agree |
| S3.04 | wpa_supplicant config generation per band (04 §4) + `wpa_supplicant@` units started over D-Bus through `skein-systemd` (ADR-186) + ctrl-socket events (peer up/down); takes over the static mesh's renderer and wpa_supplicant units (ADR-100) | S3.04c, S3.03, S3.01m, S3.02 | 3-node mesh formed by radiod (replaces S2.03 static mesh); `mesh-3` with `mesh_nolearn` set by radiod; the renderer moves into skein-radio-core with its snapshots; control-socket events parsed by a pure parser; transcripts recorded from the `wpa-supplicant` and `mesh-3` VMs (ADR-175); `mesh-3`'s IPv6 checks (S2.24) stay green; the renderer moves without `Display`, the passphrase written only through the zeroizing render; the renderer writes `scan_freq` and an `id_str` of 16 random bytes (ADR-209), a band's file only while its unit is stopped, the core decides an adoption from the shell's reads and alone builds `Adopted` (ADR-197), in `/run/skein/radiod`, which radiod's restarts keep (ADR-209), and the ping loss across a radiod restart measured (ADR-191); radiod's command bound and the units' `TimeoutStopSec`/`JobTimeoutSec` as S3.04d measured and set them (ADR-192, ADR-208); radiod passes skein-systemd a `Within` bound, never `AsSystemctl` (ADR-199) |
| S3.04a | Decide: how radiod runs wpa_supplicant (the `wpa_supplicant@` units over D-Bus, 03 §5, or child processes it supervises, S3.04), whether skein-sim's systemd client becomes a shared crate, and where the control-socket adapter lives until linkd uses it (ADR-186) | S3.03 | ADR merged; 03 §5, 07 §6.3/§7 and S3.04 agree |
| S3.04b | `skein-systemd`: skein-sim's systemd client (the manager's proxy, the job wait, the job results) sealed and moved with `git mv` into a crate of its own, with a validated unit name, a re-export shim in skein-sim and its dependency list (ADR-186) | S3.04a | skein-sim's systemd tests run in skein-systemd; VM `sim-testbed` and `sim-power` green; `cargo tree -p skein-systemd` has no netlink, rustls or plotters |
| S3.04c | skein-systemd narrowed: call sites on `skein_systemd::` paths, the shim removed, its `pub` surface reviewed, the move in `.git-blame-ignore-revs` | S3.04b | no shim left; `cargo doc` green |
| S3.04d | radiod's command bound measured first: the `wpa_supplicant@` units in `radios.nix` (ADR-209's configuration path and control directory) over skein-systemd, their start and stop job durations measured in the `wpa-supplicant` VM test; the bound, the maximum × 2 rounded up to 100 ms and below 5 s, one Rust constant; the units' `TimeoutStopSec` and `JobTimeoutSec` checked against it (ADR-208); `/run/skein` from a tmpfiles rule, `0755 root root`, the static mesh's `RuntimeDirectory=skein` dropped (ADR-209) | S3.04c | each job's maximum and p99 and the number of runs in the PR; `unit-job` takes the bound as an argument, for the re-measurement at WPR.2; an eval check through `nix/checks/rust-fixtures/fixtures.nix` fails a unit timeout above the constant; a bound that would reach 5 s goes back to the owner |
| S3.05 | Regdomain IT + runtime validation (mounting/profile; failed band down only, B16; unset mounting → mesh5 down, B14; `uas` → mesh5 off); A11 in the regdb's encoding with the new profile field `maxEirpMw` + build check A17 (ADR-083) | S3.04 | T28 runtime cases pass in VM |
| S3.06 | DFS: CAC handling, radar event → next pair of `chan-seq-v1`, non-occupancy, no-pair → mesh5 down + alarm (05 §3.4) | S3.05 | dfs-radar scenario: single node moves after radar to the next pair (whole-mesh follow comes in S4.06); `dfs-radar-exhaust` (radar on every pair → `mesh5` down + alarm) and `dfs-radar-return` (the first pair again after the 30-min non-occupancy; ≥ 31 min, local or weekly) in the library (ADR-187); DFS typestate in skein-radio-core; `compile_fail,E0599` for transmitting before CAC (ADR-175) |
| S3.06b | Decide: a restarted node's broadcasts vs its peers' seqno window, together with #164 (BLA) (ADR-141) | S3.06, S2.28 | ADR merged; `rg "one local" docs/plan` consistent with it; the chosen follow-up row (S3.06c or S3.09i) added |
| S3.06d | Decide: mDNS and LLMNR never cross the mesh; amends ADR-042/069 (ADR-142) | S3.06 | ADR merged with D1–D4; 04 §7 ruleset passes `nft -c -f`; `rg mDNS docs/plan` shows the new text |
| S3.06e | Node image: no mDNS/LLMNR responder (resolved with LLMNR and mDNS off, no Avahi); eval tests (ADR-142) | S3.06d | eval: reference node has Avahi off and resolved LLMNR/mDNS off; enabling either fails evaluation |
| S3.07 | batman-adv via genl: `bat0`, hard-ifs (mesh24 first = primary), options (04 §5: orig/elp 1000, multicast_mode 1, fanout 16, DAT, BLA, bonding 0); replaces the static mesh's `bat0` (ADR-100); refuses a hard-if below `IPV6_MIN_MTU`, with its reason (ADR-171); `bat0` created with IPv6 disabled before it comes up, a networkd `.network` with `LinkLocalAddressing=no` (ADR-180) | S3.04, S3.06b, S3.06e | `batctl` shows expected options in VM; every originator announces `have_mc_ptype_capa` (`mcast_flags_json`); unit test: a hard-if of 1279 B refused; the batman-adv requests in skein-netlink, with recorded replies (ADR-178); networkd's `.network` type has no IPv6 field (ADR-180 item 9) |
| S3.07b | Decide: IGMP segmented at `bat0` (no MLD: no IPv6 crosses it, ADR-180): a querier on every node with its timers, `bat0` a router port; amends ADR-042 (ADR-143) | S3.07 | ADR merged with D2–D5 values and sources; ADR-42 marked; docs agree |
| S3.08 | Bridge `br0` = bat0 + EUD port: snooping, querier, static mdb entries (SA, GeoChat, TGs), MTU 1560/1500 (fallback 1460 + MSS + DHCP 26); removes the rest of the static mesh and `skein-static-mesh` (ADR-100); `br0` and the EUD port get `disable_ipv6` = 1 before they come up (ADR-180) | S3.07, S3.07b | VM: mdb entries present; T25 TCP 1500 across 3 hops; the rtnetlink requests in skein-netlink, with recorded replies (ADR-178); `mesh-3`'s IPv6 checks stay green without the static mesh |
| S3.08b | Decide: the anycast service IP on `br0`: `/32 scope host`, ARP sysctls, source selection, counters, withholding; amends ADR-065 (ADR-144) | S3.08 | ADR accepted with D1–D8; ADR-65 marked; 04 ruleset passes `nft -c -f` |
| S3.08c | Decide: the EUD port never elects a querier nor becomes a multicast router port; amends ADR-042/057 (ADR-145) | S3.08 | owner's decision on A–D recorded on the issue; ADR-145 lands with S3.09b |
| S3.08d | Decide: limits on ARP, IPv4 broadcast and 224.0.0.0/24 from the EUD toward the mesh; amends ADR-042 (ADR-146) | S3.08 | ADR merged with D1–D9 and values; §7 ruleset loads with `nft -c -f`; 01/02/04/08/10/12 updated |
| S3.09 | nftables (JSON API) bridge filter: DHCP/NetBIOS/SSDP/LLMNR drops, only IPv4 and ARP across `bat0` (ADR-180), mDNS 10/s, anycast-IP isolation on bat0 (04 §7) | S3.08, S3.06d, S3.08b, S3.08c, S3.08d | VM `dhcp-isolation`; VM `ipv4-only` (T35); anycast never seen on bat0; the ruleset rendered by skein-radio-core with an insta golden file; the shell applies it (ADR-175); the `bat0` rules built from `MeshEtherType`, in the golden file (ADR-180 item 9) |
| S3.09b | EUD port: IGMP/MLD queries dropped in bridge prerouting before snooping, `multicast_router 0`; VM test `eud-querier` (ADR-145) | S3.09, S3.08c | VM `kernel` and `eud-querier` pass (a querier behind the EUD port neither shadows nor wins; the control shows it would) |
| S3.09c | radiod: a querier on every node with ADR-143's timers, `bat0` a router port, IGMP dropped toward `bat0` (no IPv6 crosses it, ADR-180) | S3.09b, S3.07b | `sim-multicast`: querier state and router ports as the ADR says; after the grace window no originator wants all IPv4 multicast |
| S3.09d | Bridge filter: EUD → mesh flood limits (ARP bucket per EUD, IPv4 broadcast, 224.0.0.0/24) with reason counters; VM test `eud-floods` (ADR-146) | S3.09c, S3.08d | VM `eud-floods` cases 1–10; golden nft JSON; every reason's metric equals its nft counter |
| S3.10 | DSCP rewrite on EUD ingress + bulk CS1 (10.88.0.0/16) + tc policers (video 5 Mb/s, bulk 2 Mb/s); no `ip6 dscp` rewrite, as the EUD's IPv6 never leaves the node (ADR-180) | S3.09 | VM `qos-dscp`: marks and caps verified; the rules and policers rendered by skein-radio-core with insta golden files; the shell applies them (ADR-175) |
| S3.10b | Owner desk check: Android and macOS (an iPhone if available) on DHCP option 3 alone, 3 + 6, and neither | — | results posted on S3.10d |
| S3.10c | Decide: on an unprovisioned node, how the EUD reaches the dashboard (ADR-147 or a section of ADR-144) | S3.08b | decision recorded; 04 §7/§9 and 07 §7.4/§9 updated; S3.11/S3.12/S7.07 acceptance extended |
| S3.10d | Decide: the EUD gets DNS exactly when it gets a router (DHCP options 3 + 6 together); amends ADR-043/065 (ADR-148) | S3.10b | ADR accepted with D1–D5; `rg` for "option 3 only" matches only ADR-65's body; the toggle default stays off |
| S3.11 | dnsmasq generation: DHCP 10.73.N.100–199, no options 3/6 by default, hosts file hook; DHCPv4 only: no IPv6 `dhcp-range`, no router advertisements, never option 108 (ADR-180) | S3.09, S3.10c, S3.10d | EUD namespace gets lease from own node only (T4 part); the configuration rendered by skein-radio-core with an insta golden file; the shell applies it (ADR-175); its DHCPACK has no option 108, and no router advertisement reaches the EUD link; no type holds option 108 or an IPv6 range (ADR-180 item 9) |
| S3.12 | Anycast service IP 10.73.255.254 on br0 + local services reachability (NTP, HTTP placeholder) | S3.09, S3.08b, S3.10c | VM `eud-services` (partial) |
| S3.12b | radiod withholds the service IP while its bridge filter is missing; leak reports (`service-ip-withheld`, `service-ip-leak-*`) | S3.12 | unit tables; VM `eud-services`: filter deleted → address withdrawn and re-added; a local leak is counted and reported |
| S3.13 | chrony: mesh peering (no GNSS), PPS option for hardware | S3.04 | T20-sim (peering) passes |
| S3.13b | batman-adv: relays forward the multicast packet type at the frame's priority: carried patch, ADR, `sim-multicast` relay TID test (ADR-149) | S3.13 | patch applies without fuzz; `vm-sim-multicast` relay subtest green; a stock run fails it (shown in the PR) |
| S3.13c | Docs: which batman-adv frames carry which access category (03 §6.1, 04 §10, 08 T13); V-NET-13 answered | S3.13b | links and REUSE green; every edited line cites ADR-149 or a source line |
| S3.14 | Sim tests: T4 partition/merge, T13 per-hop AC (capture QoS control), T22 EUD without IGMP, T24 radiod part | S3.10–S3.13, S3.09b, S3.09c, S3.09d, S3.12b, S3.13b, S3.13c | scenarios pass at 5 and 20 nodes; every scenario asserts `frames` of `non-batman` max 0 (T35) |
| S3.15 | radiod docs + close M1c | S3.15a | 50-node local run attached |
| S3.15a | Decide: skein-sim's pure airtime core as a crate of its own, by the timings of S3.02e and S3.14 | S3.14 | decision with `--timings` and incremental numbers; an ADR amending ADR-179 if it moves |
| S3.16 | Record the skein-common split (ADR-190): skein-common as shared types only; `skein-settings` (node settings), `skein-profiles` (profile data), `skein-passphrase`, `skein-config` (the validator); skein-api on shared types; amends ADR-075, ADR-114, ADR-177, ADR-178, ADR-188 | S3.01d | ADR merged; 07 §6.3, §7, §9 and AGENTS.md consistent; S4.01b's ADR number freed (#695 took ADR-187) |
| S3.16a | Split, seal 1: `TxLevel`, `Regdomain` and `ProfileName` into skein-common's `radio` module, `Callsign` into `identity`; node-id-v1 through `NodeId`'s public API (ADR-190) | S3.02b, S3.01o | no shared-type module names a configuration-side module (shown in the PR); tests, golden JSON and node-id-v1 vectors unchanged |
| S3.16b | Split, seal 2: the passphrase as a module of its own (type, errors, path, file read), used by `config::load` (ADR-190, ADR-115) | S3.16a | the module names no other `crate::` path; labels unchanged |
| S3.16c | Split, seal 3: the node settings as a module (`NodeSettings`, `SettingsError`, a `load` that never reads the passphrase), `ConfigError` wrapping `SettingsError` transparently (ADR-190, ADR-076 item 3) | S3.16b | the settings name only shared types; labels, messages and error precedence unchanged; with a passphrase file it cannot read, the settings load and `config::load` gives `config-io` |
| S3.16d | Split, seal 4: the profile data names no TX power formula, configuration or channel sequence; `PowerLimits` beside `BandLimits`; `PROFILES_PATH` (ADR-190) | S3.16c | shown in the PR; tests unchanged |
| S3.16e | `skein-passphrase` moved out of skein-common with `git mv`, with its dependency list and `AGENTS.md` (ADR-190) | S3.16d | renames only; `cargo tree -e normal -p skein-passphrase` matches its list |
| S3.16f | `skein-config`, the validator, moved out with `git mv`: configuration, checks, plans, the TX power formula, the channel sequence, the keystream, node-id-v1 and the fixtures (ADR-190) | S3.16e | renames only; its tree matches its list; `nix/checks/rust-fixtures/fixtures.nix` paths follow |
| S3.16g | `skein-settings` moved out with `git mv` (ADR-190) | S3.16f | renames only; its tree matches its list |
| S3.16h | `skein-profiles` moved out with `git mv`; skein-common left with the shared types (ADR-190) | S3.16g | skein-common's tree has no serde_json, toml, sha2, chacha20 or zeroize; skeinctl's drvPath unchanged after a validator-only edit; the moves in `.git-blame-ignore-revs` |
| S3.16i | Split narrowed: the five crates' `pub` reviewed; a Nix check of which binaries may contain skein-passphrase, skein-api's clients among them (ADR-190, ADR-198) | S3.16h | each item's visibility listed in the PR; a seeded violation fails the check |
| S3.16j | skein-api's mirrors retired: the closed sets its bodies carry (down kinds, missing items, configuration error kinds) are the validator's own enums, written by their text forms; the conversions stay its `From` impls (ADR-198) | S3.01h | no enum in skein-api copies a domain one and no test compares copies; the golden JSON byte-identical |

### S4 — Mesh services: `skein-gossipd`, `skein-linkd` (`M1d`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S4.01 | `skein-proto`: Envelope + NodeAnnounce, LinkSummary, TalkerEvent, VideoSource, SyncRequest, RadarEvent (04 §14) + golden encodings + 900 B guard | S3.15 | unit tests |
| S4.01a | `skein-gossip-core`: inputs, steps, commands and outcomes; the wire module, where prost stays (S4.03 adds the HMAC and replay check that alone builds the verified packet); its dependency list (ADR-175) | S4.01 | decision-vector tests; `cargo tree -p skein-gossip-core` has no tokio |
| S4.01b | Decide: how local state and events (RadarEvent, TalkerEvent, VideoSource, position) reach gossipd, and their skein-api types | S4.01a | ADR merged; 07 §7 updated |
| S4.02 | gossipd transport: multicast 239.73.0.1:7373 on br0, TTL 1, AF41, jittered announce | S4.01b | 3 nodes exchange announces in VM |
| S4.03 | Whole-packet HMAC (HKDF from passphrase, salt mesh ID) + replay protection (boot_id, seq) (ADR-060) | S4.02 | T30: spoofed/replayed/unsigned packets rejected |
| S4.04 | Node table: stale/expire, boot_id reset, duplicate node_id conflict (+ ARP probe), profile mismatch; API `/nodes`, SSE `/events`, metrics | S4.03 | unit + VM tests; `/nodes` and `/events` bodies in skein-api, golden JSON shared by server and client tests (ADR-177) |
| S4.05 | SyncRequest behaviour; rate limits | S4.04 | new node learns mesh in < 2 intervals (T16) |
| S4.05a | Decide: the in-process medium (ADR-181 item 4): a connectivity schedule each test states, or skein-sim-model's scenarios (through a harness crate or a dev-dependency, ADR-188) with a rule for what a budgeted direction of the link plan delivers | S4.05 | ADR-181 amended with the choice and, for scenarios, the rule and its source |
| S4.05b | In-process tests of several gossip cores on virtual time: an event queue, S4.05a's medium, the properties of T16 and of stale and expire (ADR-181 stage 2) | S4.05a | fixed seed in `nix flake check`; a failing seed kept as a named case |
| S4.06 | radiod integration: dnsmasq hosts from gossip; RadarEvent publish/consume → whole mesh follows; safety net (no mesh5 peers 30 s) | S4.05b, S3.06 | T24 full (all nodes move together; `dfs-radar` judges every node's move, ADR-187); the client on skein-runtime and skein-api (ADR-177) |
| S4.07 | linkd telemetry: station dump, survey, batman neighbours/originators (genl), per-band health; path API `/path/{N}`, `/links`, SSE; metrics | S4.07b | values match `iw`/`batctl` in VM |
| S4.07a | The unprivileged daemons load `skein-settings`, which has no passphrase code (the crate from S3.16c and S3.16g; ADR-076 item 3, ADR-190) | S3.16g | linkd's shell loads the node settings in a test without read access to the passphrase file |
| S4.07b | `skein-link-core`: `observe(sample, now)` on skein-common's `radio` vocabulary, its dependency list (ADR-175) | S4.07a | decision-vector tests; `cargo tree -p skein-link-core` has no tokio |
| S4.07c | `skein-wpa`: the wpa_supplicant control-socket adapter as a crate of its own, as ADR-186 says, before linkd first uses it | S4.07 | transcripts replayed in radiod's and linkd's tests |
| S4.08 | linkd gray-zone state machine (GOOD/MARGINAL/BLOCKED, hysteresis, never-partition, dry-run); resolve V-NET-8 (peer suppression with SAE) in sim | S4.07c | T15 ≤ 2 route changes/min; the state machine in skein-link-core; the simulator's traces replayed (ADR-181 stage 1) |
| S4.09 | linkd dead-neighbour detection → peer removal, incl. the stale peer after a neighbour's reboot (04 §13, #367; the criterion's ADR); firmware-hang detection hook (quirk) → radiod reload API (B2) | S4.09a | link_cut scenario: peer removed ≤ 3 × ELP; stale peer (04 §13): removed by the ADR's criterion (proposed: station alive, no ELP from it for 3 × ELP), and the band peers again; decision table test (station present, inactive time, TX failures, batman's last ELP → outcome with reason) |
| S4.09a | Quirk descriptors moved from radiod's shell into a crate of their own, read by radiod's and linkd's shells (ADR-185) | S4.08 | linkd reads the hang patterns without depending on radiod |
| S4.10 | Congestion hints API (channel busy, control-airtime %) | S4.07 | API returns values consistent with S2.12a and S2.12b |
| S4.11 | Sim tests T15, T16 (20 nodes CI, 50 local), T30; close M1d | S4.10 | reports attached |

### S5 — batman-adv fast repair (`M1e`) — all `risk:high`
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S5.01 | Baseline: measure stock reroute times (T3/T12) in chain/diamond scenarios | S4.11 | report with stock p50/p95 |
| S5.02 | Patch Part A (04 §6): ELP "dead" flag; router comparison uses min(stored path, current link throughput); module param `fast_repair` | S5.01 | builds against pinned batman + latest kernel |
| S5.03 | Nix packaging (`nix/pkgs/batman-adv/patches/`), sim + image use the patched module; CI build | S5.02 | VM shows `fast_repair=1`, `mesh-3` included |
| S5.04 | Validation: T3/T12 p95 ≤ 1.5 s dual-band; node-churn (with ≥ 8 reboots, so that some restarted seqnos look older, about ½ each: 04 §6.1, #367) + gray-zone with loop detection (TTL-exceeded / duplicate counters) | S5.03 | thresholds met; no loops; the reroute after a reboot recorded with stock batman too (baseline: up to the 200-s purge, 04 §6.1) |
| S5.05 | If p95 > 1.5 s: apply levers (mesh5 ELP lower, then orig 500 ms) and re-run T11 subset; record ADR | S5.04 | decision recorded (or N/A) |
| S5.06 | Patch documentation (rationale, upstream-readiness notes); close M1e | S5.05 | docs merged |

### S6 — Gateway (`M1f`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S6.01 | Sim uplink: WAN namespace per gateway node with fake internet + DNS; uplink events (`uplink_down`/`uplink_up`/`uplink_unreachable`) become real | S5.06 | scenario can cut/restore a gateway's internet |
| S6.02 | Gateway node (`gateway.uplink_enabled`): eth WAN DHCP client, NAT, WAN input drop, MSS clamp, `gw_mode server` + bandwidth (default 10/10); the WAN IPv4 only, `disable_ipv6` = 1 on it (ADR-180) | S6.01 | VM: EUD behind node reaches fake internet via gateway; the WAN holds no IPv6 address |
| S6.02b | Gateway fail-fast: no un-NATed packet leaves the WAN; a mid-stream TCP segment without conntrack state gets a RST (kernel config) | S6.02, S6.01 | golden nft JSON; VM: a flow without conntrack gets `ECONNRESET`; 0 packets from 10.73.0.0/16 on the WAN; `checks.kernel-config` |
| S6.02c | Decide: radiod chooses the gateway; stale or unicast-dead gateways are skipped; amends ADR-043 (ADR-150) | S6.02 | ADR merged with the option and its values; #78 and #81 synced |
| S6.03 | Client nodes: `gw_mode client`; selected gateway (genl) → N → default route 10.73.G.1; DNS forward to gateway | S6.02, S6.02c | route follows batman selection |
| S6.03b | Unicast liveness probe of the selected gateway: skip a gateway batman still announces but that does not answer (ADR-150) | S6.03, S6.02c | transition and selection tables; VM: `br0` down and `jam_band` on the selected gateway → the client moves within the ADR's bound |
| S6.04 | Uplink health (carrier + lease + 2 pings/5 s; 3 fail withdraw, 3 ok restore) (B1) | S6.03, S6.03b | withdraw/restore observed |
| S6.05 | EUD default-route toggle: DHCP option 3, forwarding, CS1 + cap | S6.04 | toggle on/off verified in VM |
| S6.06 | T23 two gateways failover ≤ 30 s (sim) + VM test `gateway-2`, with an assert metric of each client's selected gateway and its switch, scraped each second (ADR-133) | S6.05 | both pass |
| S6.07 | Study: flow pinning across a gateway switch (D0–D3); close M1f | S6.06 | voluntary switch rate from S6.06's report; decision recorded; follow-up issue if D1/D2 |

### S7 — Dashboard and `skeinctl` (`M1g`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S7.01 | Dashboard skeleton (axum + askama + htmx, embedded assets), LAB MODE banner, aggregated `/metrics`, served on br0 + anycast | S6.06 | HTTP tests |
| S7.02 | Node status page: bands, channels, mounting/profile, CAC state, warnings, health | S7.01 | renders with live data in VM |
| S7.03 | Mesh nodes table (gossip): staleness, conflicts, mismatches | S7.02 | VM test with 3 nodes |
| S7.04 | Topology view (server-rendered SVG from LinkSummary/batman) | S7.03 | snapshot test |
| S7.05 | Links page (linkd: states, throughput, signal, gray-zone) | S7.04 | renders |
| S7.06 | Map page (positions from gossip; simple SVG, no tiles in v1) | S7.03 | renders positions from sim |
| S7.07 | Config editing (node.toml fields 07 §9) with `skein-common` validation; provisioning asks for node ID (suggested by `node-id-v1`), mesh name and passphrase (ADR-079); apply via radiod; confirmation dialogs (mounting/profile/mesh name) | S7.02 | VM: edit → radiod state changes; invalid input rejected; edits through radiod's `POST /apply` with `If-Match`, the passphrase through `PUT /passphrase` (ADR-182) |
| S7.08 | Actions: update upload (stub until S8.05), factory reset (B3) | S7.07 | buttons call APIs; tests |
| S7.09 | `skeinctl`: status, nodes, links, path, profile, apply, dump, update, factory-reset | S7.08 | integration tests; `apply` through radiod's `POST /apply` with `If-Match` (ADR-182) |
| S7.10 | Close M1g: VM test editing config end-to-end | S7.09 | green |

### S8 — OS image on x86 QEMU (`M1h`)
Uses the `x86-bench` platform (07 §1) in QEMU now; the same platform later runs on WPR mini PCs.
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S8.01 | `image.repart` layout: ESP, root-a/b (erofs + verity), persist, containers | S7.10 | image builds |
| S8.02 | UKI + systemd-boot + verity root hash; QEMU UEFI boot | S8.01 | boots to multi-user in VM test |
| S8.03 | Immutable system: /etc overlay, userborn, `nix.enable=false`, perlless/minimal, volatile journald, `/persist` binds, atomic writes | S8.02 | closure size report; read-only root verified |
| S8.04 | systemd-sysupdate (root + UKI), boot counting + bless, release artefacts | S8.03 | update to slot B in VM |
| S8.05 | Update via skeinctl/dashboard upload (local dir) + forced-bad-image rollback (T18) | S8.04 | T18 VM passes |
| S8.06 | Factory reset: wipe /persist + containers; boot-menu entry (B3) | S8.05 | VM test |
| S8.07 | Watchdog: RuntimeWatchdogSec 30 s, RebootWatchdogSec 10 min, per-service WatchdogSec 10 s, 5 restarts/60 s → reboot (B2); T27-VM | S8.03 | hung service recovered ≤ 15 s |
| S8.08 | Power-pull robustness in VM (kill QEMU during writes, ≥ 50 cycles) (T26-VM) | S8.03 | config intact, boots to mesh |
| S8.09 | Release workflow: naming, SHA256SUMS, BUILD_INFO.json, bench-results link (07 §5.4) | S8.04 | tagged dry-run release |
| S8.10 | aarch64 generic image build in CI (no board) to keep the closure cross-arch; close M1h | S8.09 | builds |

### S9 — Studies and sim-core exit (`M1 Sim core`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S9.01 | T11 overhead study: matrix (nodes, ELP/OGM, beacon_int, max peers, density ≤ 8 vs 20 in range) | S8.10 | report; budgets 10 %/20 % checked |
| S9.02 | Timer ADR (finalise values per ADR-024/056 levers) + apply in profiles | S9.01 | ADR merged; tests updated |
| S9.02b | Owner study: capture real ATAK and iTAK mesh traffic over USB Ethernet as fixtures (sizes, rates, formats) | — | summary table and fixtures with provenance merged; `reuse lint`; the throwaway key marked as test data |
| S9.03 | T1, T2 (dual vs better single band), T7 multicast scaling: the envelope per traffic class (ADR-171) | S9.02, S9.02b, S2.26, S3.08 | reports |
| S9.04 | Full scenario set at 50 nodes locally; memory/time report | S9.03 | report attached |
| S9.05 | Exit review: requirements traceability (REQ-NET/REG/MGT/PLT covered), docs updated, tag `v0.1.0-simcore` | S9.04 | owner sign-off |

### S10 — Hardware hand-over package (`M1x`)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| S10.01 | Platform contract: what a `skein.platform` module must provide (kernel/DT, interface naming, PCIe card + power, USB gadget controller, I²C EEPROM, audio, GNSS UART/PPS, watchdog, storage layout, boot chain) + template module `platform/template.nix`; source of the SoC unique ID for the node-ID suggestion (ADR-079) | A7.01 | doc + template eval test |
| S10.02 | Hardware requirements spec (from 06, REQ-HW2, ADR-061/066/067): blocks, interfaces, power budget, connectors, RF ports, thermal, test points, open choices (card at WPR.1, SDI at WP5.1) | S10.01 | doc reviewed by owner |
| S10.03 | Bring-up images (x86-bench + generic aarch64) with per-block test services: console, storage, PCIe card enumerate + mesh up, USB gadget, I²C EEPROM MAC, CSI capture, audio loop, GNSS/PPS, watchdog | S10.01 | images build; each test prints PASS/FAIL |
| S10.04 | Bring-up checklists per block with pass criteria + G1 kit evaluation checklist (06 §2) | S10.03 | docs merged; close M1x |

### A — Apps in simulation (`M2s Apps in sim`) (after S9, before S10, still no hardware)
| ID | Title | Dep | Acceptance |
|---|---|---|---|
| A1.01 | cotd skeleton; TAK protobuf (takproto) + XML encoder; radio PLI (uid SKEIN-<N>, a-f-G-U-U-S-R, 10 s/25 m) | S9.05 | decodes with a reference CoT parser |
| A1.02 | EUD-attached suppression (link + lease + ARP) | A1.01 | marker suppressed in sim |
| A1.03 | Position sharing: gpsd (fake in sim) first, EUD self-PLI adoption; NMEA GGA+RMC ≥ 1 Hz to EUD:4349 (D5) | A1.02 | EUD namespace receives NMEA |
| A1.03b | Owner check: how ATAK and iTAK data packages cross Skein (six cases) | A1.03 | table of the six cases with evidence and app versions; V-EUD-10, T31/T37, R.5 and A6.01 rows added |
| A1.03c | Decide: data packages: a documented limitation, or a node-local Marti subset; clarifies ADR-033 (ADR-152) | A1.03b | ADR accepted; option 2 → new 12 §5 tasks with `eud-services` cases; option 1 → the limitation in 09 and 10 |
| A1.03d | Decide: ATAK AES-256 mesh encryption on EUDs (ADR-153) | A1.03 | ADR merged; plan docs updated; follow-up issue exists |
| A1.03e | Decide: how cotd treats the EUD's SA: pass-through (P0) or policy (P1), mechanism and values (ADR-154) | A1.03d, S9.02b, S9.03 | ADR merged with values and sources; run report in `sim/reports/`; A1.04b–e rows added (P1) or not (P0) |
| A1.04 | CoT TCP endpoint :8087 on anycast: bridge SA/GeoChat ↔ TCP, client CoT republished, no echo | A1.03, A1.03c, A1.03e | VM `eud-services`: TCP client sees mesh SA |
| A1.05 | Camera markers (SKEIN-<N>-CAM, RTSP URL) from VideoSource gossip (stub source) | A1.04 | marker emitted |
| A2.01 | pttd skeleton + GStreamer (gstreamer-rs) pipeline builder; audio I/O abstraction (ALSA loopback in sim) | A1.05 | pipeline starts in VM |
| A2.02 | Talkgroups: per-TG multicast groups (239.73.16.n), CS6, RTP PT 111, marker/timestamps, RTCP SR + SDES callsign | A2.01 | capture shows correct RTP/RTCP |
| A2.03 | Dual-watch mixer (0/−6 dB, ducking −12 dB) + adaptive jitter buffer 40–120 ms + late join | A2.02 | T5 late-join in sim |
| A2.04 | Opus FEC: encoder loss hint adaptation + decoding FEC + PLC ≤ 200 ms | A2.03 | lossy-link scenario intelligibility metric (PESQ/POLQA proxy or loss counters) |
| A2.05 | Floor control (300 ms busy, first-talker lock), tones, PTT input abstraction (API, evdev, hidraw) | A2.04 | T5 floor tests |
| A2.06 | TalkerEvent gossip + dashboard talker display | A2.05 | dashboard shows talker |
| A2.07 | umurmur per node + Mumble bridge client (TG01–TG16) | A2.06 | T19 with a Mumble test client in EUD namespace |
| A2.08 | Latency measurement harness (loopback, 3 hops) — T5/T19 latency | A2.07 | ≤ 300 ms unloaded in sim |
| A3.01 | videod skeleton; sim source (videotestsrc) → x264 HQ/LQ ladder (1080p30 3 Mb/s / 640×360@15 0.5 Mb/s, GOP 1 s) → MPEG-TS 4×188 → multicast CS3 | A2.08 | stream received by a node |
| A3.02 | VideoSource gossip + camera marker via cotd | A3.01 | marker URL points to anycast RTSP |
| A3.03 | MediaMTX per node on anycast :8554; `runOnDemand` → `skein-videod relay <S>` (D2) | A3.02 | EUD namespace plays RTSP (ffprobe) |
| A3.04 | HQ/LQ selection D1 (linkd path API, continuity-counter loss) + keyframe switching | A3.03 | T29 decision vectors; switch on fade scenario |
| A3.05 | T6/T32-sim: no stall > 2 s, LQ always flows, 2 sources | A3.04 | pass at 20 nodes |
| A4.01 | eudd: EUD-attached state from link/lease/ARP (sim veth) | A3.05 | state API correct |
| A4.02 | USB gadget configfs builder (NCM first + ECM, self-powered) tested against a fake configfs tree | A4.01 | golden configfs tree test |
| A4.03 | 24AA02E48 reader (I²C) + fallback MAC + dashboard warning (D6) | A4.02 | unit tests with mocked I²C |
| A5.01 | Containers: podman bridged (10.88.0.0/16), cgroup caps, CS1 marking; T21 | A4.03 | voice latency unchanged within 10 % |
| A6.01 | (optional, owner-triggered) Phones in the sim: host USB-C Ethernet adapter bridged into a sim node's EUD namespace; ATAK/iTAK smoke test | A5.01 | manual checklist |
| A7.01 | Sim acceptance: AT-v1 software steps runnable in sim (PLI, GeoChat, PTT incl. Mumble, video auto entry, failover, gateway, update/rollback in VM); tag `v0.2.0-simapps` | A5.01 | report + owner sign-off |

Totals: S0 12 · S0b 16 · S0c 17 · S1 23 · S2 78 · S3 93 · S4 19 · S5 6 · S6 10 · S7 10 · S8 10 · S9 6 · S10 4 · A 28 = **332 issues** (S1.04, S1.20, S2.05, S2.06, S2.09 and S2.12 split into a/b, S2.02 and S2.10 into a/b/c, S2.13 into a/b/c/d, S2.14 into a–g; S1.14–S1.21 from ADR-085; S2.18/S2.19 from ADR-087; S2.20 from ADR-088; S2.21 from ADR-109; S3.01b from ADR-086; S2.22–S2.28, S3.06b–S3.13c, S6.02b–S6.07, S9.02b and A1.03b–A1.03e from the 2026-12 network review; S2.29–S2.61 from the 2026-12 Rust review; S0.13–S0.28 from the 2026-12 CI analysis; S0.29–S0.45 from the 2027-01-01 Nix review (ADR-221); S3.01c–S3.01n, S3.02a–S3.02m, S3.03a, S3.04a–S3.04c, S3.15a, S4.01a/b, S4.05a/b, S4.07a–S4.07c and S4.09a from the 2026-12 architecture review; S3.01o–S3.01u, S3.02n–S3.02v and S3.16–S3.16j from the 2026-12-31 Rust review; S3.01v–S3.01x and S3.04d from the owner's decisions of 2026-12-31, ADR-206–ADR-211)
(agents may split larger ones; expect ~150–200 after splitting).

---

## 6. Hardware phases (outline; detailed when the collaborator joins)

| Phase | Roadmap | Content | Owner / inputs |
|---|---|---|---|
| H0 | — | Collaborator onboarding: S10 package, platform contract, open choices | collaborator + owner |
| H1 | WPR (MR) | x86 RF bench: box choice, **card decision (WPR.1, V-HW-11 vendor docs)**, mt76 soak, fast repair on air, multicast with real phones, DFS, MTU; V-EUD-5/6, V-NET-14 | owner (software), collaborator (bench) |
| H2 | G1 | SoM gate: desk research, buy 1 kit + riser, smoke test with S10.03 images, ADR, buy 5 | collaborator |
| H3 | WP3 | Platform bring-up: boot chain in Nix, kernel/DT, image + A/B on the kit (reuse S8) | collaborator + agents |
| H4 | WP4 | Radios on the SoM: card, both bands, regulatory on hardware, measurements HW-M1..M3 | both |
| H5 | WP5 | Video on hardware: SDI bridge (sourcing WP5.1), CSI-RX, Wave5 HQ, libyuv LQ, V-VID-6 | both |
| H6 | WP6 | Voice on hardware: NATO 6-pin adapter (preamp, accessory power), Vx interop, iPhone Mumble | collaborator (adapter) + agents |
| H7 | WP7 | EUD + GNSS on hardware: USB gadget (NCM/ECM), 24AA02E48, NEO-F10T + PPS, EUD guide | both |
| H8 | WP8 | Conducted rig: diplexers, hobby attenuators both bands, `skein-bench` driver | collaborator |
| H9 | WP9 | Integration: 6-node tests, QoS T13, gateway T23, reliability T26/T27, **AT-v1 → v1.0** | both |
| H10 | WP10 | v2 carrier (KiCad), enclosures, PRC battery reuse, PD, knobs, field trials M6 | collaborator |
| Later | WP5.6, L1–L5 | adaptive encoder (TI wave5 patches), RoIP, ATAK plugin, Bluetooth, BLOS, US profiles | — |

Software that can move earlier when hardware appears: `skein-bench` attenuator driver (H8) reuses `skein-sim`
scenarios; the x86-bench image from S8 is already the WPR image.

---

## 7. Risks specific to execution
| ID | Risk | Mitigation |
|---|---|---|
| E-1 | No KVM on GitHub-hosted runners → VM tests slow/impossible | closed in S0.07: KVM works on `ubuntu-24.04` runners; TCG fallback kept for the case it changes |
| E-2 | 20-node nightly does not fit 16 GB | lean node profile (S2.15b), measured by `sim-scale` (S2.15a); reduce to 15; 50 nodes stay local |
| E-3 | hwsim/wmediumd fork behaviour differs from mt76 (rates, HE, DFS) | sim results are relative; calibrate in H1 |
| E-4 | Single sequential agent + full review → throughput bottleneck | small PRs; strict issue templates; owner reviews daily |
| E-5 | Latest-kernel churn breaks batman/patches (N17) | weekly next-kernel CI job (S2.16); pin per release |
| E-6 | Agents invent values | `needs-decision` rule; reviews check against docs/plan |
| E-7 | Apps in sim diverge from hardware realities (audio devices, encoder) | quirk/abstraction layers; hardware phases re-validate (H5–H7) |

---

## 8. First week (concrete)
1. S0.01–S0.03: repo, AGENTS.md, backlog script; run it → all issues exist.
2. S0.04–S0.07: flake, workspace, CI with the KVM proof (E-1 answered on day 2–3).
3. S0.08–S0.12: aarch64 job, Cachix, batman pin, docs; close M0.
4. Start S1.01.
