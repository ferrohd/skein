# ADR-076 Runtime profile data, provisioning and node.toml handling **[Amended by ADR-077; ADR-079: item 4; ADR-182: radiod writes `node.toml` and the passphrase file]**

- **Status:** Accepted
- **Date:** 2026-12-18
- **Amends / supersedes:** amends ADR-072 (runtime parity consequence), ADR-075 (contents of `skein-common`), 05 §4
  (runtime column), 05 §5.2/§5.4,
  07 §4/§8.2/§9, 08 T8/T28 (passphrase location, first boot, unreadable `node.toml`, profile checks build-only);
  splits task S1.04
- **Issue / PR:** #17 (S1.04a)

## Decision
Owner decisions taken while designing the runtime configuration (S1.04).
1. **Profile data is enforced by Nix only.** Nix checks every shipped profile at build time (05 §4, ADR-072) and
   writes them to `/etc/skein/profiles.json`, which lives in the read-only, verity-protected system. The runtime
   trusts that file: `skein-common` parses it strictly into typed values (unknown or missing keys, values outside
   their type and malformed 40 MHz pairs are errors) but applies no regulatory policy (no band, power or channel
   limits in Rust). Runtime checks cover only what Nix cannot see: node settings (A1, A4 mounting, A6 on `node.toml`,
   A14), the loaded regdb (A11) and driver read-back (A12).
2. **Shape agreement instead of rule parity.** A fixture (`crates/skein-common/tests/fixtures/profiles.json`) is
   parsed by the Rust tests; the flake check `profiles-fixture` (now `rust-fixtures`, ADR-077) fails when it differs from the file Nix generates, so
   a schema change on either side fails CI. Rule parity (T8) remains only where both sides check the same value:
   A6 on the Nix defaults and on `node.toml` (S1.04b).
3. **Mesh passphrase** lives in its own file `/persist/skein/mesh-passphrase`, readable only by the services that need
   it (`skein-radiod`, `skein-gossipd`); never in `node.toml`, dumps or logs. Format: 8–63 printable ASCII
   characters (0x20–0x7E).
4. **Unprovisioned node** (first boot, after a factory reset): without a mesh name and a passphrase both bands stay
   down. The operator sets them in the dashboard over the EUD port; then `mesh24` starts, and `mesh5` once the mounting
   is `ground`.
5. **Unreadable `node.toml`** (syntax error, unknown key, wrong type or value): both bands stay down and the dashboard
   shows the error; no fallback to the Nix defaults (the default 5 dBi gain could exceed the EIRP limit with a
   higher-gain antenna). Regulatory checks that fail after a successful read still take down only the affected band
   (05 §5.4).
6. **Formats.** Mesh name: 1–26 bytes of UTF-8 without control characters, so the mesh ID `skein-<name>` fits the
   802.11 limit of 32 bytes; case-sensitive ("Alpha" and "alpha" are different meshes). Callsign: 1–32 bytes of UTF-8
   without control characters (spaces allowed).
7. **S1.04 is split**: S1.04a (`profiles.json`, strict Rust parser, fixture check) and S1.04b (`defaults.toml` +
   `node.toml` schema and merge, passphrase file, node checks A1/A4/A6/A14, per-band verdict). The `node.toml` sections without
   regulatory content (`cot`, `ptt`, `audio`, `video`, `qos`, `gateway`, `eud`) stay raw tables until the task that
   implements each service types them.
8. The Nix profile types restrict 5 GHz channel numbers to 1–200 (IEEE 802.11-2020 Annex E), so the frequency
   arithmetic is bounded in both languages.

## Why
The plan asked the runtime to re-check the profile data (05 §4) without saying how it gets it. Re-checking would
duplicate every rule and limit in Rust and need a large parity test to keep the copies equal, for little gain: the
data comes from the build that checked it and cannot change at runtime. The plan also placed the passphrase both in
`node.toml` (07 §9) and as a separate secret (03, 07 §8.2), let `mesh24` run on first boot without anything to join
(05 §5.4), and did not define invalid-file behaviour or name formats.

## Rejected alternatives
- Re-running the profile checks in Rust with a Nix-vs-Rust parity test (first draft of S1.04a): every rule twice,
  ~2000 generated cases to keep them equal; a divergence could take a band down for no reason.
- Copying the profile values into Rust, or a shared data file outside `profiles.nix`: two sources, or moving the data
  away from its assertions.
- Passphrase inside `node.toml`: every reader of the configuration (dashboard, debug dumps) would hold the key.
- A build-time default mesh name: the node would still need the passphrase before transmitting.
- Falling back to the Nix defaults on an unreadable `node.toml`: may exceed the EIRP limit; per-section fallback:
  more complex for no gain, since the dashboard only writes validated files.
- Lowercase-only mesh names, ham-style callsigns: the owner preferred free text within the byte limits.

## Consequences
- 05 §4: profile-data checks are build-only; the runtime column keeps A1, A4, A6, A11, A12, A14. T8 and T28 (08),
  07 §4/§6.3 and 09 item 2.1 reworded. ADR-072's note that the runtime must reach the same verdicts on the profile
  cases no longer applies.
- ADR-075 lists "regulatory profiles and checks" and "T8 parity" as contents of `skein-common`: it holds the profile
  parser and, with S1.04b, the node-setting checks; profile data has no Rust checks. Its other decisions stand.
- Written as ADR-073 during S1.04 and renumbered when ADR-074 and ADR-075 merged first, so a newer ADR amends older
  ones.
- 07 §4, §8.2, §9 and 05 §5.2, §5.4 updated; 04 §4: `skein-radiod` writes the mesh ID hex-encoded in the
  wpa_supplicant configuration (any UTF-8 is safe) and reads the passphrase from its file.
- The dashboard (S7.07) offers mesh name and passphrase entry over the EUD port; factory reset leaves the node
  unprovisioned.
- New backlog task S1.04b; S1.07 depends on it.
