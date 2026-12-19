# ADR-077 Node configuration details **[Amended by ADR-080: item 3; ADR-085: item 2]**

- **Status:** Accepted
- **Date:** 2026-12-18
- **Amends / supersedes:** amends ADR-076 (fixture check name); details 07 §4/§9 and 05 §5.4
- **Issue / PR:** #151 (S1.04b)

## Decision
Owner decisions taken while planning the node configuration (S1.04b).
1. **Passphrase file:** reading `/persist/skein/mesh-passphrase` removes exactly one trailing `\n` or `\r\n`, so a file
   written with `echo` works; every other character counts, including leading and trailing spaces. The rest must be
   8–63 printable ASCII characters (ADR-076).
2. **Bands disabled in the image:** `skein.radios.wifi.<band>.enable` reaches the runtime as the image-only key
   `[radio.<band>] enabled` in `/etc/skein/defaults.toml`. `node.toml` cannot set it (unknown key). A disabled band
   stays down before any other check.
3. **`tx_power_dbm`** (optional request per band) accepts any finite value; the TX power formula (05 §2.3, S1.07)
   bounds it by the card maximum and the EIRP limit.
4. **`toml`** joins `skein-common`'s dependency allow-list (ADR-075, `checks.crate-deps`); `proptest` is a
   dev-dependency.
5. **Fixtures:** `checks.rust-fixtures` (replaces `profiles-fixture`) keeps every Rust test fixture generated from Nix
   equal to its source: `profiles.json`, sim-node's `defaults.toml`, and the A6 cases of `nix/tests/regulatory`
   replayed by the Rust validator (T8). `nix run .#update-fixtures` regenerates them (`nix/fixtures.nix`).

How the configuration is read (implemented in `skein-common::config`, no new decision): `defaults.toml` and
`node.toml` are parsed separately with every field optional and unknown keys rejected, then merged field by field
(`node.toml` wins; the service sections merge as raw tables). Each band gets one verdict: run with a plan only the
validator builds, or down with the first reason in this order: unreadable configuration, disabled in the image, not
provisioned, callsign required (A14), mounting unset (A1, `mesh5`), mounting forbids the band (A4), antenna data (A6).

## Why
The plan did not say how a band disabled in the image reaches the runtime, how a passphrase file written over SSH
(with a trailing newline) is read, or what range a requested TX power may have.

## Rejected alternatives
- Exact passphrase bytes: `echo` would silently leave the node unprovisioned.
- Letting `node.toml` enable or disable a band, or leaving the switch to `skein-radiod`: not in the plan's node
  settings; the verdict would not cover it.
- A range for `tx_power_dbm`: no value in the plan; the formula already bounds it.

## Consequences
- 07 §4 and §9, 05 §5.4 updated; ADR-076 decision 2 now refers to `checks.rust-fixtures`.
