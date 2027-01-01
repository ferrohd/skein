# skein-profiles

The regulatory profile data (ADR-076 item 1, ADR-190 item 3): `/etc/skein/profiles.json`'s types and its strict parse
(`ShippedProfiles::from_json`), a band's limits (`BandLimits`) with the power limits only they make (`PowerLimits`),
and the profile fixtures (ADR-200). radiod, gossipd and the dashboard read it.

- **Not here:** no Skein crate but skein-common; no async runtime, sockets, threads or clock reads; no file I/O (the
  callers read `PROFILES_PATH`). No re-check: Nix checked the profile data at build time (05 §4, ADR-076), the parse
  only types it. No TX power formula, validator or channel sequence: they are skein-config's.
- **Dependencies:** only those on its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`): `skein-common`,
  `serde`, `serde_json`, `strum`, `thiserror`.
- **Limits:** only profile data makes power limits. `PowerLimits::new` stays crate-private, pinned by a
  `compile_fail,E0624` doc test, and the profile types are not `Deserialize` outside the parse (`compile_fail,E0277`).
  Tests take other limits from `testing::power_limits`, behind `test-util`, which `checks.test-util-dev-only` keeps to
  dev-dependencies (ADR-200).
- **Fixtures:** `PROFILES_JSON` and `POWER_LIMITS_JSON` are written by Nix (`nix/checks/rust-fixtures/fixtures.nix`);
  `checks.rust-fixtures` keeps them equal to its output, and `nix run .#update-fixtures` rewrites them. Other crates
  take them from `fixtures`, never by a path into this crate; skein-config's `fixtures` re-exports `PROFILES_JSON` for
  the tests of crates that use the validator and not the profile data (owner decision of 2026-12-31 on #806).
- **risk:high:** the parse must accept every profile Nix accepts (`nix/lib/profile-types.nix`); a change to a limit's
  type or rounding needs an explicit owner decision (the root AGENTS.md, *Hard rules*).
