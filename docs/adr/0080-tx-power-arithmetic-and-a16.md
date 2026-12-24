# ADR-080 TX power formula: exact arithmetic, whole-dBm setting, check A16 **[Amended by ADR-116: item 1, rounding by unit type]**

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** details 05 §2.3 (rounding, ties); adds check A16 to 05 §4; amends ADR-077 item 3 (a
  negative `tx_power_dbm` now keeps the band down); 07 §9, 08 T8/T28
- **Issue / PR:** #20 (S1.07)

## Decision
Owner decisions taken while planning the TX power formula (S1.07). risk:high.
1. **Exact arithmetic in hundredths of a dB.** `Dbm`, `Dbi` and `Db` hold whole hundredths of a decibel, the
   resolution of the kernel's mBm and mBi (nl80211, regulatory database). A value with at most two decimals as written
   (e.g. `4.9`, `2.15`) is taken exactly. A finer value is rounded towards less TX power: antenna gain up, feed loss,
   requests and limits down. Values beyond the `i32` range saturate. The formula uses no floating point.
   Nix applies the same rule and arithmetic to the image defaults.
2. **The setting is a whole dBm, rounded down.** mac80211 sets only whole, non-negative dBm:
   `ieee80211_set_tx_power` (net/mac80211/cfg.c, checked 2026-12-19) returns `-EOPNOTSUPP` for
   `mbm < 0 || mbm % 100`. This applies to every candidate driver (mt7915e, mt7996e, ath12k), so "the driver's power
   step" of 05 §2.3 is 1 dB.
3. **New check A16** (runtime and build). The formula without `card_max`, i.e.
   `min(requested, max_conducted, max_EIRP − gain + min(feed_loss, 3 dB))`, must be at least 0 dBm, otherwise that band
   stays down (B16). It fails for:
   - a negative `tx_power_dbm`;
   - an antenna gain above the EIRP limit plus the counted feed loss (e.g. 21 dBi on `mesh24`: 20 − 21 = −1 dBm).

   Build time: Nix checks the per-band image defaults against every shipped profile, and `maxConductedDbm` ≥ 0 when
   set. Runtime: `skein-common` checks the values from `node.toml`, after A6. T8 parity is the same as for A6: the
   Rust validator replays the Nix cases.
4. **Ties report the regulatory term first.** When several terms give the same power, the limiting term reported is
   the first of max EIRP, max conducted, card max, requested. The comparison uses exact values, before rounding.
5. **Split between config time and runtime.**
   - At config time, the validator computes the ceiling (every term except `card_max`), and a running band's plan
     carries it.
   - `skein-radiod` (and the simulator) complete it with the channel's maximum from nl80211
     (`NL80211_FREQUENCY_ATTR_MAX_TX_POWER`, mBm, rounded down to a whole dBm). That step cannot fail.
   - The result is the level to set, the limiting term, the estimated EIRP (level + gain − counted feed loss) and the
     counted feed loss.

## Why
- **Floats lose a dB at exact boundaries.** Gains of 0–9.99 dBi and feed losses of 0–3 dB on both `etsi` bands, in
  0.01 dB steps, give 216 inputs whose exact result is a whole dBm. Floating point then yields 1 dB less, e.g.
  20 − 2.24 + 0.24 = 17.999999999999996 → 17 instead of 18 dBm.
- **The same happens at A16's 0 dBm boundary.** Floating point wrongly rejects 280 exact-zero cases, e.g.
  20 − 20.1 + 0.1 = −1.4e-15. Hundredths are exact, and they are the unit the kernel and nl80211 already use.
- **A negative setting cannot be applied, and clamping it would break the limits.** mac80211 refuses a negative
  setting. Transmitting at 0 dBm instead would exceed the EIRP limit, or the operator's request. So the band stays
  down with a reason, and the dashboard can say why.
- **Reporting the regulatory term on ties is more useful.** It tells the operator what can't be raised: a higher
  request or a stronger card would not help.

## Rejected alternatives
- **Floating point, rounded down:** loses 1 dB at exact boundaries and disagrees with Nix at A16 boundaries.
- **Allowing only 0.1 dB steps in `node.toml`:** a 2.15 dBi dipole could not be entered as specified, and the rule
  would make `node.toml` unreadable (both bands down).
- **A decimal crate:** the values are fixed-point with two decimals; plain `i32` hundredths cover them with no new
  dependency.
- **Transmitting at 0 dBm for a negative request:** more power than the operator asked for.
- **Making a negative request a `node.toml` error:** it would take both bands down.
- **Reporting ties in formula order:** reports "requested" when the EIRP limit binds as well.

## Consequences
- `skein_common::units` stores hundredths; `skein_common::tx_power` holds the formula (`ceiling`, `TxCeiling`,
  `TxLevel`, `TxPower`, `Limit`).
- `DownReason::TxPowerBelowMinimum` (`tx-power-below-minimum`, check A16) comes after A6 in precedence.
- `Mesh24Plan`/`Mesh5Plan::tx_ceiling()`.
- `nix/lib/regulatory.nix` gains A16 and the same hundredths arithmetic. The radio-default cases fixture is renamed
  `radio-cases.json`.
- A new fixture `power-limits.json` holds the power fields of `etsi` and the L5 reference profiles for the formula
  tables.
- A12 (driver read-back, S3.05) compares the read-back with the computed level. Its tolerance for the driver's
  rounding is decided there.
