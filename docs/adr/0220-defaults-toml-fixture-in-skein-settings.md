# ADR-220 The `defaults.toml` fixture moves to skein-settings

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-200 item 1 (skein-config kept `DEFAULTS_TOML`)
- **Issue / PR:** —

## Decision
Owner decision of 2027-01-01. `DEFAULTS_TOML`, the reference node's `defaults.toml` as Nix writes it, moves from
skein-config to skein-settings, whose parser reads that format: each format's fixture sits beside its parser, as
ADR-200 put the profiles' in skein-profiles.
- skein-settings exposes it behind a `test-util` feature (`fixtures::DEFAULTS_TOML`, from
  `crates/skein-settings/tests/fixtures/defaults.toml`).
- skein-config re-exports it for its tests.
- `nix/fixtures.nix` writes it at its new path; `checks.rust-fixtures` compares it there.

## Why
- The fixture tests the settings' schema and merge, skein-settings' job since ADR-190; skein-config only passes the
  text on to `assess`.
- skein-settings' own tests can then read the reference defaults, which they cannot reach in skein-config: that
  crate depends on skein-settings.

## Rejected alternatives
- **The fixture stays in skein-config** (ADR-200 item 1): a crate's format tested from a crate above it.

## Consequences
- skein-settings gains a `test-util` feature with no dependency (an `include_str!`), so its list in `nix/rust.nix`
  does not change; `checks.test-util-dev-only` keeps it out of the binaries.
- The crates whose tests name `skein_config::fixtures::DEFAULTS_TOML` keep it through the re-export or name
  skein-settings' path, in the PR that moves it.
- ADR-200 marked.
