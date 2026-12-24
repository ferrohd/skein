# ADR-117 TXTIME counts the tail of one BCC encoder

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-112 item 3 (HT and VHT TXTIME)
- **Issue / PR:** #312 (item 7), #334

## Decision
Owner decision after the Rust review of 2026-12-24.
1. **The airtime's TXTIME of an HT or VHT PPDU counts the tail bits of one BCC encoder,** 6, where 802.11-2020
   (19.3.11.x, 21.4.3) counts 6 per encoder, N_ES. skein-sim (`testbed/airtime/phy.rs`), the reference
   `tools/wifi-rates-reference` and Skein's wmediumd rate model (patch 0003, ADR-089: `N_ES 1`) all do so, so they
   agree.
2. **The bound:** N_ES is above 1 only at some rates above 300 Mb/s: HT rates of three or four streams at 40 MHz, and
   VHT rates of more streams or wider channels, as the standard's tables list them. There the PSDU's data symbols are
   counted from 6·(N_ES − 1) bits fewer, at most 66 (N_ES ≤ 12), while a symbol at such a rate carries more than
   1000 bits, so a try comes out at most one symbol short: 4 µs, or 3.6 µs with the short guard interval. The rates
   rate control settles at in the simulator (ADR-089) include such VHT rates.

## Why
- The simulator accounts the airtime of the medium wmediumd models. A TXTIME that differed from wmediumd's would
  count airtime the medium does not use.
- N_ES in all three means a table per rate in Rust, Python and C, and a new wmediumd patch, for at most one symbol
  per try at the highest rates.

## Rejected alternatives
- **N_ES in all three:** see above.
- **N_ES in skein-sim only:** its airtime would differ from the medium's, and the reference vectors from both.

## Consequences
- `phy.rs` and the reference tool cite this ADR; ADR-112 is marked.
