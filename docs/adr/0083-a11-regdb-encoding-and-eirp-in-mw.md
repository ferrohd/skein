# ADR-083 A11 compares in the regulatory database's encoding; profiles carry the EIRP limit in mW

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** amends 05 §5.1 ("≥ 27 dBm") and the A11 row of 05 §4; adds the profile field `maxEirpMw`
  (05 §2.1) and the build check A17; T28 (08); task S3.05. risk:high
- **Issue / PR:** #159

## Decision
Owner decisions on #159.
1. **A11 compares power in the regdb's own encoding.**
   - **The comparison:** for each band, every rule of the loaded regulatory database that covers the band's channels
     must allow a maximum EIRP of at least the band's legal limit, as the regdb encodes it.
   - **The runtime value:** the rule's maximum is read exactly, in mBm, from nl80211
     (`NL80211_ATTR_POWER_RULE_MAX_EIRP`).
   - **The threshold:** wireless-regdb's `db2fw.py` turns a limit of P mW into ⌊100 · 10·log10(P)⌋ mBm.
   - **`etsi`:**

     | Band | Legal limit | Threshold | Stock IT rule (pinned regdb) |
     |---|---|---|---|
     | `mesh24` | 100 mW | 2000 mBm | 2400–2483.5 MHz at 100 mW → 2000 mBm, passes |
     | `mesh5` | 500 mW | 2698 mBm | 5470–5725 MHz at 500 mW → 2698 mBm, passes |
2. **Profiles carry the limit in mW.**
   - **New field:** `bands.<band>.maxEirpMw`, a number or `null`, next to `maxEirpDbm`. It holds the limit as the EU
     decision and the regdb write it:
     - `etsi`: `mesh24` 100, `mesh5` 500
     - `fcc`: 4000 on both bands (4 W, 05 §6.1)
     - `ham-us`: `mesh24` 4000, `mesh5` `null`
   - **`maxEirpDbm` stays the TX formula's input** (05 §2.3, ADR-080). It is the limit as the harmonised standards state
     it: EN 301 893 V2.1.1 Table 2 gives 27 dBm for 5470–5725 MHz without TPC, and EN 300 328 gives 20 dBm.
3. **New build check A17** (every shipped profile, per band): `maxEirpMw` and `maxEirpDbm` are both `null` or both set,
   and 10·log10(`maxEirpMw`) rounds to `maxEirpDbm` (500 mW → 26.99 → 27 dBm).
4. **Implemented in S3.05, together with A11:** the profile field (Nix types, data, A17), the strict Rust parser and
   its fixture.

## Why
- **"≥ 27 dBm" can never pass.** The stock regdb stores IT's 5470–5725 MHz limit, written "500 mW" in `db.txt`, as
  2698 mBm (26.98 dBm), and the kernel reports 26 dBm (VM test `kernel`, S1.08). A11 as written would take `mesh5` down
  on every node.
- **Comparing like with like is exact.** The decision and the regdb state the same limit in mW, the standard and the
  formula in dBm. Keeping both in the profile, checked against each other by A17, gives each consumer its own exact
  form without a tolerance.
- **The mW value has to come from the profile.** It can't be recovered from the dBm value exactly (27 dBm = 501.2 mW
  would encode as 2700), and 05 §1 keeps regulatory values out of daemon code.

## Rejected alternatives
- **A11 checks only what is actually transmitted** (the formula's level): it would not notice a regdb that is stricter
  than the legal limit until a lower-gain antenna is fitted.
- **A 1 dB tolerance on `maxEirpDbm`:** a value the plan does not give.
- **The encoded threshold (2000 / 2698 mBm) stored in the profile:** a derived number stored as data.
- **Deriving mW from dBm by rounding to two significant digits:** a rule of thumb.

## Consequences
- 05 §2.1 (data model), §4 (A11, A17), §5.1, §6.1, §6.2; 08 T28; 12 S3.05 updated. The S3.05 issue (#48) is synced
  after merge.
- **Open for L5 (05 §6, ADR-068): the US entry stores the conducted limit.** The stock US entry gives 30 dBm for
  2400–2472 and 5730–5850 MHz, the conducted limit (cfg80211 applies the regdb to TX power), while `fcc`'s EIRP limit
  is 36 dBm (4000 mW → 3602 mBm). A11 for `fcc` therefore needs its own comparison, e.g. against `maxConductedDbm`,
  decided before `fcc` becomes selectable.
