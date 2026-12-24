# ADR-116 Rounding a decibel value is tied to its unit type

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-080 item 1 (how its rounding is implemented, and its other uses)
- **Issue / PR:** #312 (item 6), #334

## Decision
Owner decision after the Rust review of 2026-12-24.
1. **A value finer than 0.01 dB rounds by its unit type** (`skein_common::units`): `Dbm` and `Db` round down, `Dbi`
   rounds up. In the TX power formula this is exactly ADR-080 item 1's rule by role: limits, requests and the card's
   maximum are dBm (down), the feed loss is dB (down), the antenna gain is dBi (up), each towards less TX power.
2. **Every other use of `Dbm` and `Db` rounds down too:** received power and RSSI, SNR, and the simulator's
   impairments (`link_degrade`'s `attenuation_db`, `jam_band`'s `interference_dbm`). For an impairment that errs on
   the optimistic side, by less than 0.01 dB.
3. **A value that must round the other way gets a type of its own,** not a direction chosen at the call.

## Why
- One rule per type keeps the rounding in one place, where the TX power roles are exact, and every conversion uses
  it without a choice to get wrong.
- The error elsewhere is below every resolution the plan uses: wmediumd takes whole dB of SNR (ADR-101), radios
  report whole dBm, and the TX power is set in whole dBm (ADR-080 item 2).

## Rejected alternatives
- **The direction chosen at each conversion:** every call site would carry a choice, for errors below 0.01 dB.
- **Separate types for RSSI, SNR and impairments now:** no use yet where the direction matters.

## Consequences
- `skein_common::units` states the rule and its other uses; ADR-080 is marked.
