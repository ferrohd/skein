# ADR-095 Lists with at least one element are `vec1::Vec1`

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** — (adds `vec1` to `skein-common`'s list, ADR-075 item 4, ADR-081 item 5)
- **Issue / PR:** #222

## Decision
1. **`skein_common::non_empty::NonEmpty` is [`vec1::Vec1`](https://github.com/rustonaut/vec1)** (1.12, default
   features), re-exported under that name: code keeps writing `NonEmpty<T>`, and only `non_empty.rs` names the crate.
   It replaces Skein's own type, which stored the first element apart from the rest.
2. **Use:** `NonEmpty::try_from_vec(v)` (`.ok()` where no reason is needed), `NonEmpty::new(x)` for one element,
   `first()` without `Option`, `len_nonzero()` for the count, and the slice methods through `Deref` (`iter`, `swap`,
   `[1..]` for the rest). `non_empty::both` stays Skein's own: it combines the errors of two checks.
3. **`chan-seq-v1`** shuffles with the slice's `swap` (ADR-078). Its golden vectors from the Python reference pin the
   result.

## Why
- ADR-081 names our `NonEmpty` as own code a crate should replace. `vec1` does exactly the job: a `Vec` that keeps at
  least one element through every operation, read as a slice.
- Vetting (ADR-081 item 2), against our uses (`non_empty.rs` tests): empty input refused, order kept, `first` without
  `Option`, `len_nonzero`, swaps across the first element, a swap out of range panics, owned and borrowed iteration,
  `Clone`/`Eq`/`Hash`/`Debug`. MIT OR Apache-2.0; finished and stable (1.12.1, 2024), widely used; no dependencies
  with default features; no `unsafe`; `cargo deny` passes. It replaces about 80 lines of code and their tests.
- The ADR is required by ADR-081 item 4: `chan-seq-v1` is the order every node of a mesh must agree on (ADR-078) and
  feeds the DFS pair choice (05 §3.4).

## Rejected alternatives
- **`nonempty` 0.12:** no `swap`, which `chan-seq-v1` needs, so we would keep own code around it; public `head`/`tail`
  fields.
- **`mitsein` 0.10:** many non-empty collections we do not need; young, far less used.
- **Keep our own type:** the code ADR-081 asks to replace.

## Consequences
- `vec1` joins `skein-common`'s list in `nix/rust.nix`.
- `AllowedPairs::{first, count}` and `PairSequence::{operating, count}` are no longer `const fn` (`vec1`'s methods
  are not); no caller needed them in a `const` context.
- `NonEmpty::rest`, `count`, `one` and `from_vec` (returning `Option`) are gone; see item 2.
