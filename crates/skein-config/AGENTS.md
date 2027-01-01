# skein-config

The validator (ADR-190 item 5): the validated node configuration (`assess`, `preview`, `load`), the runtime checks A1,
A4, A6, A14 and A16 (05 §4), the verdicts and plans with their proofs, the TX power formula (`tx_power`, 05 §2.3),
`chan-seq-v1` (`chan_seq`), the keystream it shares with the simulator (`keystream`), the node-ID suggestion
`node-id-v1` (`node_id`), and the validator's fixtures (ADR-200), with skein-settings' `DEFAULTS_TOML` (ADR-220) and
skein-profiles' `PROFILES_JSON` re-exported for the crates that use the validator.

- **Not here:** no async runtime, sockets, threads or clock reads; no HTTP, protobuf, netlink or systemd. The only
  file I/O is `load`'s and `node_id::read_machine_id`'s. Nothing re-checks the profile data: Nix checked it at build
  time (ADR-076). The node settings' schema and merge are skein-settings', the profile data
  skein-profiles', the passphrase skein-passphrase's.
- **Dependencies:** only those on its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`): `skein-common`,
  `skein-passphrase`, `skein-profiles`, `skein-settings`, `chacha20`, `sha2`, `hex`, `strum`, `thiserror`.
- **Proofs:** only the validator builds a validated configuration, a `Ground`, a plan or a `TxCeiling`; their
  constructors and fields stay private, pinned by `compile_fail` doc tests whose codes `checks.cargo-doctest-codes`
  compares. The limits a ceiling takes come from a shipped profile's `BandLimits` alone; tests build others through
  skein-profiles' `testing` (ADR-200).
- **Errors:** every `kind()` label, message and the order in which errors are reported stay as they are (ADR-190
  item 8); `ConfigError` wraps the settings' `SettingsError` transparently.
- **One read of `node.toml`:** `load` reads it once, first, and takes its `Revision` (ADR-182 item 4) from the bytes
  it assesses, so the two never come from different files; a file that was read has one whatever its bytes hold
  (owner decision of 2027-01-01, #840). `NodeFile` tells the three states apart, absent, read with its revision and
  unreadable (#950), and `Loaded::revision` is derived from it.
- **Frozen algorithms:** `chan-seq-v1` and `node-id-v1` give the same output in every version (ADR-078, ADR-079);
  their golden vectors come from the independent Python references in `tools/`.
