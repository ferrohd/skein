# AGENTS.md — instructions for AI coding agents (and humans)

Skein is an open-source MANET radio (dual-band Wi-Fi 6 mesh with 802.11s + batman-adv, NixOS, Rust).
Work is driven by GitHub Issues generated from `docs/plan/12-execution.md`. One issue = one pull request.

## Before you start an issue
1. Read this file, `docs/plan/README.md` and every document/ADR linked in the issue's **Context** section.
2. Check the issue's **Depends** issues are closed. If not, stop and say so.
3. Stay inside the issue's **Scope**; anything else goes into a follow-up issue (same milestone).
4. If the issue is larger than about one day of work, split it into new issues and implement only the first part.

## Hard rules
- **Never guess values** that are not in `docs/plan/` (channels, power, timers, ports, addresses, thresholds).
  If something is missing or contradictory: stop, label the issue `needs-decision`, and propose options.
- **Decisions are ADRs.** Never change an existing ADR in `docs/plan/02-decisions.md` silently; add a new ADR
  (`docs/adr/`, or the next ADR number in 02) that supersedes or amends it.
- **Regulatory limits and assertions** (`05-regulatory-profiles.md`, profile data, Nix assertions, TX power formula)
  are `risk:high`: change them only with an explicit owner decision referenced in the PR.
- **Kernel code** (batman-adv patch, kernel config) is `risk:high` and GPL-2.0-only.
- **Never weaken, skip or delete tests** to make CI pass. Fix the code or explain in the PR why the test is wrong.
- **No secrets in the Nix store** or in the repository (passphrases, keys). Secrets live in `/persist` at runtime.
- **No `unsafe` Rust** outside clearly marked FFI wrappers.
- Keep PRs small and focused; update docs in the same PR when behaviour changes.

## Repository map
| Path | Content |
|---|---|
| `docs/plan/` | The plan: scope/requirements (01), decisions/ADRs (02), architecture (03), networking (04), regulatory (05), hardware (06), software (07), simulation/testing (08), roadmap (09), risks/verification (10), glossary (11), execution backlog (12) |
| `docs/adr/` | New ADRs after bootstrap (one file each) |
| `flake.nix`, `nix/` | Nix flake, NixOS modules (`nix/modules/skein`), packages (`nix/pkgs`), VM tests (`nix/tests`) — from S0.04 |
| `crates/` | Rust workspace — from S0.06 |
| `hosts/` | NixOS configurations (sim-node, simhost, x86-bench, evk-*, carrier-reva) |
| `sim/` | Simulator scenarios and report summaries |
| `tools/` | Developer tooling (e.g. `tools/gh-backlog`) |

## Commands
Available as the corresponding bootstrap tasks land (S0.04–S0.07):
| Purpose | Command |
|---|---|
| Dev shell | `nix develop` |
| Format | `nix fmt` |
| All checks (CI equivalent: fmt, lint, unit, eval and VM tests) | `nix flake check` |
| Rust tests | `cargo nextest run` |
| Rust lint | `cargo clippy --all-targets -- -D warnings` |
| Licence check | `reuse lint` |
| Simulator (from S2) | `nix run .#sim -- <scenario>` |

Run `nix flake check` (or at least the checks relevant to your change) before pushing.

## Test levels
Unit (`cargo nextest`) · NixOS VM tests (3–5 nodes, `nix/tests`) · simulator scenarios (`sim/scenarios`, nightly ~20
nodes, 50 nodes locally) · later: x86 RF bench, conducted bench, field. Networked behaviour needs a VM or sim test,
not only unit tests. Test IDs (T1…T34) are defined in `docs/plan/08-simulation-testing.md`.

## Conventions
- Rust: edition 2024, `tokio`, `tracing`, `serde`/`toml`, `thiserror`/`anyhow`, `prost`, `axum`; `clippy -D warnings`.
- Nix: `nixfmt`; options under `skein.*`; assertions mirror runtime validation in `skein-common`.
- Commits: Conventional Commits, DCO sign-off (`git commit -s`), reference the task ID (e.g. `S1.04`) in the body.
- Licensing: REUSE. New source files carry SPDX headers
  (`SPDX-FileCopyrightText: 2026 Alessandro Ferrara` + `SPDX-License-Identifier: AGPL-3.0-or-later`;
  kernel/DT code `GPL-2.0-only`; docs `CC-BY-SA-4.0` via `REUSE.toml`). Add a licence text to `LICENSES/` with the
  first file that uses it (`reuse download <SPDX-ID>`).
- PR description: what/why, linked issue (`Closes #N`), how it was tested, docs touched, risk notes.

## Definition of done
Code formatted and linted · unit tests (+ VM/sim test for networked behaviour) · docs updated in the same PR · REUSE
compliant · CI green · reviewed and merged by the owner (squash merge into `main`).
