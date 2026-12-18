# ADR-074 Rust toolchain: latest stable from rust-toolchain.toml

- **Status:** Accepted
- **Date:** 2026-12-18
- **Amends / supersedes:** — (amends 07 §2 and §3)
- **Issue / PR:** owner request, no backlog task

## Decision
1. **One file names the toolchain:** `rust-toolchain.toml` at the repository root, `channel = "stable"`, profile
   `minimal` plus `rustfmt`, `clippy`, `rust-src` and `rust-analyzer`.
2. **Nix reads it through `rust-overlay`** (new flake input, follows `nixpkgs`). The locked rust-overlay revision in
   `flake.lock` fixes the exact release, so CI (x86_64 and aarch64), the dev shell and every developer using Nix run
   the same compiler. At the time of this ADR that is Rust 1.100.1.
3. **Used everywhere Rust runs:** crane builds and checks (`overrideToolchain`), the dev shell, the pre-commit clippy
   hook and treefmt's rustfmt. nixpkgs' own `rustc` (kernel, cargo-nextest, cargo-deny, other nixpkgs packages) is
   not replaced: the overlay only adds `rust-bin`.
4. **`rust-version` in `Cargo.toml`** (`[workspace.package]`, inherited by every crate) names the toolchain's minor
   release (`"1.100"`). `checks.rust-version` fails when the two differ; patch releases need no edit.
5. **Bumps are manual for now:** `nix flake update rust-overlay`, then `nix flake check`; a new minor release fails
   `checks.rust-version` until `rust-version` names it, and new clippy findings are fixed in the same PR, so `main`
   never meets a new compiler unreviewed. An automated weekly bump needs a GitHub App token or a fine-grained PAT,
   because pull requests opened with `GITHUB_TOKEN` do not start CI.

## Why
- nixos-26.11 ships Rust 1.99.1; the owner wants the latest stable release everywhere. Rust 1.100 brings Cargo's
  own lints (`[lints.cargo]`, e.g. `unused_dependencies`, which replaces `cargo-machete`), dependency cooldowns and
  the stable never type.
- A floating toolchain resolved separately by CI and by developers gives them different compilers and turns `main` red
  when a new release adds a lint. Resolving `stable` only through the locked rust-overlay keeps every Nix user and CI
  on one release while the file still says "latest stable".
- `rust-overlay` evaluates purely (hashes in tree, updated daily) and reads rustup toolchain files directly; the
  `rust-toolchain.toml` is also what rustup and editors outside Nix understand.

## Rejected alternatives
- **Rust from nixpkgs** (previous state): lags the stable release by up to a nixpkgs release cycle.
- **An exact version in `rust-toolchain.toml`** (e.g. `1.100.1`): identical results for rustup users too, but every
  bump edits two files; the owner chose `stable`.
- **fenix**: equivalent, but reading a toolchain file needs a hash per release.
- **Replacing nixpkgs' `rustc` globally**: rebuilds the kernel and every Rust package in nixpkgs and loses the binary
  cache.

## Consequences
- 07 §2 (dev environment, bump procedure) and §3 (flake inputs) updated; `AGENTS.md` lists the bump command.
- Developers using rustup without Nix follow their own `stable` and may be ahead of CI; CI is the reference.
- Follow-up when a token exists: a scheduled bump workflow.
