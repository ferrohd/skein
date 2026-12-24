# ADR-118 The structure of `allowedPairs` is the profile type's, for every profile **[Amended by ADR-123: item 2, the width and the selection rule are the type's only; `allowedPairs` has one definition]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-072 item 4 (where A2's structural rules live); 05 §4 (A2)
- **Issue / PR:** #312 (item 2), #336

## Decision
Owner decision after the Rust review of 2026-12-24. `risk:high` (profile data types).
1. **The profile type checks the structure of `allowedPairs` for every profile** (`nix/lib/profile-types.nix`):
   - each entry is a 40 MHz pair `[ primary secondary ]` of 5 GHz channels with `secondary = primary + 4` and the
     primary on the 802.11 40 MHz raster (36 + 8k up to 140, 149 + 8k up to 173), the rule `skein-common` applies
     (`Pair40`, `regulatory/freq.rs`);
   - the list is non-empty and holds no pair twice (ADR-072 item 4's reasons).
2. **A2 keeps the `etsi` policy only:** each pair inside 5470–5725 MHz, DFS with a CAC of at least 60 s, the EIRP limit,
   and the hash selection (05 §4).

## Why
- Rust's parser rejected empty lists, duplicates and off-raster pairs for every profile, while Nix checked them only
  inside A2, which applies to `etsi` alone. An L5 profile that Nix accepted would have failed on every node at runtime,
  taking both bands down. With the rule in the type, Nix and Rust agree for every profile, and the build fails first.
- The structure is not regulatory policy: no profile may have an empty list, a duplicate (which biases `chan-seq-v1`,
  A-REG-2) or a pair that is not a 40 MHz pair.

## Rejected alternatives
- **Relaxing Rust for profiles other than `etsi`:** it would accept lists that `chan-seq-v1` cannot use as the plan
  defines it.
- **Leaving it until L5:** the gap would stay open for every L5 profile written before then.

## Consequences
- `nix/lib/regulatory.nix`: A2 no longer checks the structure. `nix/tests/regulatory`: every case also runs through the
  profile type, and the structural cases (including new ones for `fcc`) expect a type error.
- `profiles.json` and every shipped value are unchanged. 05 §4 notes the structure under its conventions.
- ADR-072 is marked.
