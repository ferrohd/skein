# skein-settings

The node settings (ADR-085's term; ADR-190 item 2): `/etc/skein/defaults.toml` and `/persist/skein/node.toml`, their
schema, their merge field by field with `node.toml` winning, their typed values (`NodeSettings`, `RadioSettings`),
their errors (`SettingsError`, `SettingsErrorKind`) and their `load`. Every daemon reads them.

- **Not here:** no Skein crate but skein-common; no async runtime, sockets, threads or clock reads. It never reads the
  mesh passphrase (ADR-076 item 3): `Paths` has no field for it, a `compile_fail` doc test pins that. No profile data,
  no validator: the checks of 05 §4 and the verdicts are skein-config's.
- **Dependencies:** only those on its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`): `skein-common`,
  `serde`, `toml`, `strum`, `thiserror`.
- **Service sections:** they stay raw tables (`Section`), which each service types in its own crate (ADR-076 item 7):
  `NodeSettings::section::<T>` and `NodeToml::section::<T>` read one as the reader's own type, so no toml type is in
  their API (nor in `SettingsError`: `DefaultsTomlError` wraps the parser's). One toml item stays on purpose:
  `merge_tables`, for the simulator, whose scenarios hold node settings as `node.toml` tables merged as the node merges
  its two files (ADR-091 item 2): one definition of the merge.
- **Errors:** every `kind()` label and message stays as it is, and so does the order in which errors are reported
  (ADR-190 item 8): `defaults.toml` before `node.toml`, then the missing values in the order of `RadioKey`; within a
  file, of two errors, the one first in toml's key order is reported, because toml's map is a `BTreeMap` without
  `preserve_order` (#873). Each settings label is written once, on `SettingsError`'s variants, whose strum
  discriminants are `SettingsErrorKind` (ADR-216); the validator's `ConfigErrorKind` nests it.
- **Tests:** the parser's tests are here, so `cargo nextest run -p skein-settings` runs them; they read the reference
  node's `defaults.toml`, `fixtures::DEFAULTS_TOML`, which Nix writes (`nix/checks/rust-fixtures/fixtures.nix`,
  `checks.rust-fixtures`) and other crates' tests take behind `test-util` (ADR-220). skein-config keeps one test per
  settings error kind that shows it through the validator.
