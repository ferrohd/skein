# ADR-081 Prefer a vetted crate over own code

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** amends ADR-048 (reuse-first covers crates of any size) and ADR-075 item 4 (how a crate joins
  `skein-common`'s list)
- **Issue / PR:** owner request, no backlog task

## Decision
1. **Order of preference** for Rust code: `std`, then a crate already in `[workspace.dependencies]`, then a new crate
   that passes the vetting below, then own code. Own code where a vetted crate would do needs a reason in the PR.
2. **Vetting.** A new crate is added only when every point holds, checked before it is adopted:
   - **Fit:** it does the job we need, not a similar one; the PR's tests run it against our own cases (plan cases,
     fixtures, golden vectors).
   - **Guarantees:** what we rely on is documented and covered by its semver promise, e.g. the same output across
     releases where nodes must agree (ADR-078 rejected `rand`'s shuffle for lacking it), strict parsing, no panic on
     untrusted input.
   - **Our rules:** its types stay at the boundary and do not reach domain logic (`AGENTS.md`, parse at the boundary;
     `api-dont-leak-types`); async crates run on tokio; it builds for `x86_64-linux` and `aarch64-linux` with the
     pinned toolchain (ADR-074); only the features we use are enabled.
   - **Health:** `cargo-deny` passes (licence, advisories, sources); it is maintained, or finished and stable; its
     maintainers are known or it is widely used; its `unsafe` is limited to what its job needs. The reviewer judges;
     there are no numeric thresholds.
   - **Cost:** the crates it adds to `Cargo.lock` (`cargo tree`), duplicate versions and build time weigh less than the
     code and tests we would otherwise own.
3. **Record:** the PR's *New dependencies* section (`.github/pull_request_template.md`) holds, per new crate, its
   purpose, the alternatives including own code, the cases it was tried against, the guarantees relied on, its health
   and the crates it adds. PR review is the decision.
4. **An ADR is still needed** for a crate in security or cryptography, a wire format or protocol, the async runtime or
   a framework, or a `risk:high` path (regulatory, kernel), and for replacing a crate that an ADR or the reuse map
   (07 §6.1) names.
5. **`skein-common` keeps its list** (`checks.crate-deps`, ADR-075): it stays pure. Adding a pure crate to it follows
   items 2–3; it needs an ADR only when item 4 applies.

## Why
- ADR-048 made reuse the rule for components (wpa_supplicant, GStreamer) to keep the code one developer maintains small
  (risk R14), but said nothing about smaller crates or how to judge one. `AGENTS.md` only said where a dependency is
  declared, and every crate added so far was recorded in an ADR (ADR-077 item 4, ADR-078). Adding a crate looked like a
  decision to avoid, and own code followed: `skein-common` has its own `NonEmpty` and MAC parsing.
- Reuse pays only when the crate solves the actual problem: `rand` would have made `chan-seq-v1` depend on sampling
  that is not promised to stay the same (ADR-078), and a crate with a large dependency tree for a few lines of code
  costs more than it saves. Running the crate against our own cases before adopting it is what shows this.
- `cargo-deny` (07 §3) already checks licences against ADR-001, advisories, yanked versions and sources; the vetting
  does not repeat it.

## Rejected alternatives
- **Any crate without vetting:** crates that solve only part of the problem, and more supply-chain exposure.
- **An ADR for every new crate** (the practice so far): the cost pushes towards own code, against ADR-048.
- **cargo-vet or cargo-crev audits:** reviewing every version of every crate is too much for one person; `cargo-deny`
  covers licences and advisories.
- **Numeric health thresholds** (release age, downloads): arbitrary, and finished crates rarely publish releases.

## Consequences
- `AGENTS.md` (hard rule *Decisions are ADRs*, Conventions, Rust code conventions), 07 §6.1–6.2, 10 R14, the PR
  template and the `crate-deps` comment in `nix/rust.nix` updated; ADR-048 and ADR-075 marked.
- Hand-written fakes stay (`AGENTS.md`, external systems behind ports): an own-code choice with its reason, as item 1
  asks; they replay recorded transcripts, which `mockall` does not.
- Follow-ups: vet crates for own code that already exists (e.g. `NonEmpty`, MAC parsing), one issue per replacement; a
  dependency cooldown (`.cargo/config.toml`, `proj-dependency-cooldown`) once the owner sets the minimum age.
