# ADR-212 skein-netlink's dependency list gains `strum`, so `NetlinkSocket` derives `VariantArray` in every build

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-178 item 5 (skein-netlink's dependency list)
- **Issue / PR:** #662 (S3.02c), from the review of PR #821

## Decision
Owner decision of 2027-01-01. skein-netlink's dependency list in `nix/rust.nix` (`checks.crate-deps`) gains `strum`,
and its manifest `strum.workspace = true`, so `NetlinkSocket` derives `strum::VariantArray` in every build, as the
workspace's enums with a list of their variants do (ADR-094), not only in tests.

## Why
- **The derive is production code today:** skein-sim's `NetlinkSocket` derives `VariantArray` in every build
  (`crates/skein-sim/src/testbed/netlink/connection.rs:33`), and its tests go over `NetlinkSocket::VARIANTS`.
- **A test-only derive is refused:** `checks.test-code-placement` (S3.02q, ADR-176 item 5) allows no `cfg_attr` and no
  test-gated item in a production file but the declarations of its test modules (`nix/rust.nix:523-538`). The derive
  would otherwise have to become a hand-written impl in a test-only file, a copy of the variant list.
- **No package is added:** skein-netlink depends on skein-common, whose list has strum (ADR-094) and which builds it
  with the workspace's one set of features; the derive costs only its expansion.

## Rejected alternatives
- **`#[cfg_attr(test, derive(VariantArray))]`:** refused by `checks.test-code-placement`, and a variant list that exists
  only in tests.
- **A hand-written `VARIANTS` in a test-only file:** a second list of the variants to keep equal, where ADR-094 derives
  one.

## Consequences
- S3.02c (#662, PR #821): `strum` on skein-netlink's list, with a comment citing this ADR, and in its manifest.
- ADR-178 marked.
