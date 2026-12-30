# ADR-188 No crate layers: dependency lists for the pure crates and the daemon cores **[Amended by ADR-190: item 2, the split's crates have their lists]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-176 items 1–3 (the layers, `checks.crate-layers`, the lists of layers 0–2) and
  ADR-181 item 4 (the harness crate's reason)
- **Issue / PR:** #651 (S3.01e), #683

## Decision
Owner decision of 2026-12-30, on reviewing S3.01e's implementation (#683).
1. **Crates have no layers.** No table in `nix/rust.nix` gives a crate a number, and no check constrains which way a
   path dependency points. `checks.crate-layers` is dropped before it merges.
2. **Dependency lists** (`checks.crate-deps`, ADR-075 item 4, ADR-114 item 4) are required for the pure crates and
   the daemon cores: skein-common, skein-proto, skein-sim-model, skein-api and each `skein-*-core` (ADR-175). A new
   one joins with its list. Any other crate may have one (skein-systemd's, ADR-186).
3. **ADR-176 items 4–6 stay:** each binary built from its own crates, the test-only names, `test-util` only from
   dev-dependencies (`checks.test-util-dev-only`).
4. **The layer numbers written in ADR-177, ADR-178, ADR-179, ADR-185 and ADR-186** describe a crate's role (a pure
   library, an adapter, a shell library) and constrain nothing.
5. **S4.05a's scenarios option** (ADR-181 item 4) no longer needs the harness crate `skein-dst` for a rule: a core's
   tests may use skein-sim-model's scenarios through a dev-dependency. S4.05a weighs the two on their own merits.

## Why
- What the cores need is that no async runtime, socket or I/O crate reaches them; their dependency lists check that
  directly, crate by crate.
- Cargo refuses dependency cycles, and a crate with only a binary target cannot be used as a library, so the two
  failures the layers guarded against most are already errors.
- The owner judged the layer table and its check not worth their cost: a number per crate to keep current, a rule to
  argue about at each extraction, an eval test of its own.

## Rejected alternatives
- **Layers kept as a convention, without the check:** a rule nobody checks drifts, and its numbers would still be
  argued over in reviews.
- **The check as #683 first implemented it** (ADR-176 items 1–3).

## Consequences
- `nix/rust.nix`: no layers, no `checks.crate-layers`; `nix/lib/crates.nix` keeps the binaries' closures and the
  `test-util` rule, and `checks.eval-crates` tests those.
- AGENTS.md (*Conventions*: the dependency lists replace the layers; a crate's own `AGENTS.md` names no layer) and
  07 §6.3. ADR-176 and ADR-181 marked.
- 12 §5: S3.01e, S4.05a and S4.09a without layers.
