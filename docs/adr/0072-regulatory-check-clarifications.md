# ADR-072 Regulatory checks: clarifications for the build-time implementation **[Amended by ADR-076; ADR-085: item 2; ADR-118: item 4, the profile type checks the structure]**

- **Status:** Accepted
- **Date:** 2026-12-18
- **Amends / supersedes:** clarifies `05-regulatory-profiles.md` §4 (A2–A8); confirms ADR-060 item 6
- **Issue / PR:** #16 (S1.03)

## Decision
Owner decisions taken while implementing the build-time checks (S1.03); `05` §4 is updated accordingly.
1. **Feed loss above 3 dB is clamped, not rejected** (ADR-060 item 6 stands). Build and runtime accept
   `feed_loss_db` > 3 dB and use 3 dB in the TX power formula. T28 (08) and roadmap item 0.4 (09) are corrected.
2. **A4 and A6 are also checked at build time.** A4: the `etsi` profile data has `mountings.uas.mesh5 = false`
   (the UAS ban in 5470–5725 MHz). A6: the per-band defaults set in Nix
   (`skein.radios.wifi.<band>.antennaGainDbi`, `feedLossDb`) are ≥ 0.
3. **Profile scope.** The 20 dBm limit of A5 and the 5150–5350 / 5725–5875 MHz exclusions of A8 apply to `etsi`
   only (the L5 `fcc` values in 05 §6 exceed them legally). The rest applies to every profile: the HE40 pair of
   `mesh24` lies inside 2400–2483.5 MHz (A5), nothing reaches 6 GHz (from 5925 MHz, A8).
4. **A2 also requires** a non-empty `allowedPairs` without duplicates: a duplicate doubles that pair's chance of
   being first in `chan-seq-v1` and breaks the uniform selection (A-REG-2, V-REG-14).
5. **A7 data**: the DFS ranges per regdomain are a table in `nix/lib/regulatory.nix` (IT: 5250–5350 and
   5470–5725 MHz), copied from the pinned stock wireless-regdb; the flake check `regdb-dfs` fails if the table and
   `db.txt` differ. A regdomain without data fails A7 (fail closed).

Interpretations fixed in the code and in 05 §4:
- A "40 MHz pair" is `[n, n + 4]`, primary below secondary (`ht40=1`, 04 §4), with `n` on the 802.11 40 MHz raster
  (36 + 8k up to 140, 149 + 8k up to 173). Frequencies: 2.4 GHz channel n at 2407 + 5n MHz, 5 GHz at 5000 + 5n MHz; a
  pair spans its two 20 MHz channels.
- "Touching" a range means overlapping it with positive width: 132+136 (5650–5690 MHz) shares only an edge with the
  weather-radar range 5600–5650 MHz and is allowed.
- Build checks run on **every profile shipped in the image**, not only the default, because `node.toml` selects the
  profile at runtime.

## Why
The plan disagreed with itself (feed-loss clamp vs reject; A4/A6 runtime-only in 05 but build-time in 09/T28; A5/A8
worded for all profiles while the L5 `fcc` data exceeds them), and A2/A3/A7 needed precise definitions to be
implemented without guessing values.

## Rejected alternatives
- Rejecting feed loss above 3 dB: contradicts ADR-060 item 6.
- Keeping A4/A6 runtime-only: a bad Nix default or an edited UAS rule would only show up on a running node.
- Parsing `db.txt` during evaluation (import from derivation): slower, more complex evaluation; the verified table
  gives the same guarantee.
- Hard-coded DFS ranges without a check: could drift from the regulatory database.

## Consequences
- `05` §4 rows A2–A8 rewritten; `08` T28 and `09` item 0.4 say "clamped".
- The runtime validator (S1.04) must reach the same verdicts; the cases in `nix/tests/regulatory/cases.nix` are plain
  data for that parity test (T8).
- Adding a regdomain (other EU countries) requires adding its DFS ranges to the table; the check verifies them.
