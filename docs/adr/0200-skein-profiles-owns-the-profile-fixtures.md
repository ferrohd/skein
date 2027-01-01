# ADR-200 skein-profiles owns the profile fixtures; tests of other crates build power limits through `test-util` **[Amended by ADR-220: item 1, `DEFAULTS_TOML` in skein-settings]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-190 items 3 and 5 (which crate holds which fixtures)
- **Issue / PR:** #727 (S3.16h), #725 (S3.16f); found in PR #780's work

## Decision
Owner decisions of 2026-12-31.
1. **skein-profiles owns the profile fixtures:** `PROFILES_JSON` (the shipped profiles, as Nix writes them) and
   `POWER_LIMITS_JSON` (the limits of the TX power formula's tables, the L5 reference data included), from
   `nix/fixtures.nix`, behind its `test-util` feature. skein-config keeps the settings' and the validator's fixtures:
   `DEFAULTS_TOML`, the radio cases, and the golden vectors of `chan-seq-v1` and node-id-v1.
2. **Power limits for tests come from a `test-util` constructor** of the profile data
   (`regulatory::testing::power_limits`, in skein-profiles after S3.16h); `PowerLimits::new` stays private to the
   profile data, with its `compile_fail` test, and `checks.test-util-dev-only` keeps the constructor out of every
   binary.

## Why
- **No dependency cycle:** skein-profiles' own tests read `PROFILES_JSON`, and skein-config depends on skein-profiles;
  fixtures in skein-config would need skein-profiles to dev-depend on it.
- **Each format's fixtures beside its parser:** the profile data's parser and its fixtures move together.
- **The validator's tests need limits made up for them** (A16 cases, the formula's tables), which only profile data
  makes; a constructor in test code alone keeps that true for production code. Reading them through the parser would
  re-check profile data at runtime, which ADR-076 leaves to Nix.

## Rejected alternatives
- **The fixtures in skein-config, skein-profiles dev-depending on it:** a cycle.
- **Test limits parsed from JSON:** a runtime check of profile data (ADR-076).

## Consequences
- S3.16f and S3.16h: the fixtures' files and `nix/fixtures.nix`'s paths follow their crate; `checks.rust-fixtures`
  unchanged otherwise.
- Before S3.16f: the constructor, and the validator's tests on it.
