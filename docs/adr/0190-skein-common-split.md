# ADR-190 skein-common holds the shared types; the configuration side moves into skein-settings, skein-profiles, skein-passphrase and skein-config **[Amended by ADR-198: items 7 and 9, skein-api depends on the domain crates; ADR-200: items 3 and 5, the profile fixtures in skein-profiles]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-075 item 1 (what skein-common holds), ADR-114's rejected alternative "Splitting
  `skein-common` too", ADR-177 items 2–3 (skein-api holds no conversion; its dependencies), ADR-178 item 4 (the
  `radio` module's contents), ADR-188 item 2 (the crates with a dependency list)
- **Issue / PR:** #719 (S3.16); the Rust review of 2026-12-31 (#702)

## Decision
Owner decisions of 2026-12-31.
1. **skein-common holds the shared types only:** `name`, `error`, `non_empty`, `units`, `mtu`, `testing` and
   `VERSION`; the `radio` module (ADR-178 item 4, plus `TxLevel`, `Regdomain` and `ProfileName`); `identity`
   (`NodeId`, the MAC types, the address plan, `MeshName`, `MeshId`, plus `Callsign`). No file I/O, no hashing, no file
   format, no secret. Its dependencies: serde, strum, thiserror, vec1, hex.
2. **skein-settings: the node settings** (ADR-085's term): `defaults.toml` and `node.toml`, their schema, merge and
   typed values, the service sections as raw tables that each service types in its own crate (ADR-076 item 7), their
   errors and their `load`, which never reads the passphrase. Its dependencies: skein-common, serde, toml, strum,
   thiserror.
3. **skein-profiles: the profile data** (ADR-076 item 1): `profiles.json`'s types, `BandLimits` with the power
   limits it alone makes (`PowerLimits`, `MaxEirp`, `MaxConducted`), and its loader. Its dependencies: skein-common,
   serde, serde_json, strum, thiserror.
4. **skein-passphrase: the mesh passphrase** (ADR-076 item 3, ADR-115): the type, its errors, its path and its file
   read. Its dependencies: thiserror, zeroize.
5. **skein-config: the validator**, the validated node configuration: `assess`, `preview` and `load`; the checks A1,
   A4, A6, A14 and A16 (05 §4); the verdicts, the plans and their proofs; the TX power formula (05 §2.3);
   `chan-seq-v1`; the keystream; node-id-v1; the fixtures. Its dependencies: the four crates above, sha2, chacha20,
   strum, thiserror, hex.
6. **The graph:** skein-common ← skein-settings, skein-profiles ← skein-config; skein-passphrase depends on no Skein
   crate. No cycle. Each of the five crates has its dependency list in `nix/rust.nix` (ADR-188).
7. **skein-api depends on skein-common only:** its wire types, its label mirrors and its own `CheckId`. The
   conversions from the validator's types are free functions in each server's shell (radiod's from S3.01m; until then
   in skein-api's integration tests): skein-api holds no conversion.
8. **Errors stay as they read:** skein-config's `ConfigError` wraps skein-settings' `SettingsError` transparently;
   every `kind()` label, message and the order in which errors are reported stay the same.
9. **Who links what:** gossipd uses skein-settings, skein-profiles and skein-passphrase, never the validator; linkd,
   pttd, videod, cotd and eudd use skein-settings and never link the passphrase's code; radiod and the dashboard use the
   validator. A Nix check lists the binaries that may contain skein-passphrase.
10. **The migration:** S3.02b (#661) adds the `radio` module; the TX power proof is sealed (S3.01o); four seals inside
    skein-common (S3.16a–d); four moves with `git mv`, top down because bottom up would make a cycle: skein-passphrase,
    skein-config, skein-settings, skein-profiles (S3.16e–h); then the narrowing (S3.16i). skein-api leaves the
    validator at once (S3.16j).

## Why
- **The owner's goals,** in this order: lighter dependency trees, smaller rebuild fan-out, one job per crate. A
  risk:high review boundary was not one of them.
- **Lighter trees:** skein-common pulls 26 packages into skein-systemd today, which uses only its `name` module; it
  would pull 33 into skein-netlink (ADR-178). After the split: 1 and 8. link-core: 43 packages in total, 15 after
  (`Cargo.lock`, 2026-12-31).
- **Rebuild fan-out:** once the daemons exist, an edit to the validator rebuilds radiod, the dashboard and skein-sim
  only; to the profile data also gossipd; to the passphrase radiod, gossipd and skein-sim. Configuration-only edits were
  31 % of skein-common's history. radiod and skein-sim compile all five crates, so the node image and every VM test
  still rebuild on any edit; the savings are the other daemons' package builds, on both architectures.
- **ADR-114's objection no longer holds:** "no consumer needs a part of it". Of 172 files that use skein-common, 140
  use only shared types; skein-systemd uses only `name`; skein-api and skein-radio-core never use `identity`; the
  coming adapters (skein-netlink, skein-wpa, the quirk descriptors) and link-core need only shared types.
- **Profile data of its own:** gossipd needs it without the validator: the gossip interval (`gossipIntervalS`, 05
  §2.1), and in ham profiles no HMAC and the callsign in every packet (05 §6.2).
- **The passphrase of its own:** ADR-076 item 3 lets only radiod and gossipd read it; a crate makes that visible in
  the graph and checkable in Nix.

## Rejected alternatives
- **skein-common whole** (ADR-114's view, ADR-178's plan): the adapters compile 26–33 packages they never use, and
  every edit recompiles every crate.
- **One configuration crate beside the shared types:** Nix spares only skeinctl; every future daemon rebuilds on a
  validator edit.
- **Two crates** (the settings holding the profiles and the passphrase, and the validator): the small daemons compile
  serde_json and link the passphrase's reader, and an edit to the profile data rebuilds every daemon.
- **By domain, the checks in a regulatory crate:** the checks use the configuration's types (a cycle), and the
  keystream or node-id-v1 beside the identity types would push chacha20 or sha2 onto every user of a MAC address.

## Consequences
- 07 §6.3: the crate rows. AGENTS.md *Crate dependencies*: the crates with a list. ADR-075, ADR-114, ADR-177, ADR-178
  and ADR-188 marked.
- Notes the split makes stale, kept as history: ADR-175 item 4 and ADR-177 call ADR-183 and ADR-182 "reserved"; both
  are recorded. ADR-177 reserves ADR-187 for S4.01b; ADR-187 is the scenario library (#695), and S4.01b's decision gets
  its number when it is recorded. ADR-178 calls ADR-186 "reserved"; it is recorded.
- Rows S3.16–S3.16j (#719–#729); issues amended: #662 (after the last move; no sha2, chacha20, toml, serde_json or
  zeroize in skein-netlink's tree), #677 (delivered by skein-settings), #659 (radiod uses the validator and takes
  skein-api's conversions), #88, #673, #664.
