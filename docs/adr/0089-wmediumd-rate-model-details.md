# ADR-089 wmediumd's rate model in S2.19: 802.11's codes, legacy receive rates, contention kept, zeroed stations

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-087 item 3 (the 4/5 code; the receive rate of codings no legacy rate has);
  07 §5.2, 08 §2.2/§2.3/§4; 12 §5 (S2.19)
- **Issue / PR:** #198, #205, #209 (S2.19)

## Decision
Owner decisions while implementing S2.19.
1. **802.11's convolutional codes only.**
   - **5/6:** the error model gains the free distance and distance spectrum of the 5/6 code, which 802.11 uses (HT MCS 7,
     VHT MCS 9). The fork's `per()` read past its array for it.
   - **4/5:** dropped, with the 802.11n rate tables that used it and that were never read. 802.11 has no 4/5 code. This
     replaces "gains the free distances of the 4/5 and 5/6 codes" in ADR-087 item 3.
2. **Receive rate.** A delivered HT or VHT frame carries the legacy rate with the same modulation and coding (ADR-087
   item 3). Where no legacy rate has them (64-QAM 5/6, 256-QAM), it carries the next slower one: 54 Mb/s. The
   receiving radio reports that rate (`iw` rx bitrate, radiotap).
3. **Contention stays as the fork models it.**
   - **What it is:** every attempt costs DIFS plus its airtime. A failed attempt adds an ACK (14 bytes at 6 Mb/s), a
     retry adds a backoff, and a successful frame pays neither.
   - **The consequence:** simulated throughput is above hardware's. 08 §2.2 documents it; no patch.
4. **Zeroed stations (#209), fixed in S2.19.** The fork reads an uninitialised station frequency for path-loss SNRs. A
   fifth patch allocates stations with `calloc()`.
5. **Tests of the rate model.**
   - **Unit test:** `tools/wifi-rates-reference`, written from the standard's equations, emits test vectors. The
     package's check phase links a C harness with the patched `rates.o` and `per.o` and compares them.
   - **Uninitialised reads:** the check phase also loads a configuration of each mode under valgrind (#209).

## Why
- **Codes.** The distance spectra follow from 802.11's code (K = 7, generators 133/171, punctured as 17.3.5.6 and
  19.3.11.6). The reference derives them and reproduces d_free 10, 6, 5, 4 and the fork's coefficients, which ns-3's
  YansErrorRateModel also uses. A 4/5 entry would have no source and no rate.
- **Receive rate.** The kernel rejects a receive rate past the band's legacy rates, so every delivered frame needs one.
  The next slower rate keeps the order of the rates.
- **Contention.** A backoff and ACK model is a modelling project of its own. 08 §2.2 already rules the simulator out
  for absolute range and throughput; rate control and routing depend on the error model, which S2.19 fixes.
- **#209.** S2.19's VM test runs seven stations, and path-loss mode failed in every run: two stations 10 m apart
  never heard each other. The fix is one line. A test that depends on the heap layout can't guard it, hence valgrind.
- **Two implementations.** A model checked only against itself repeats its own mistakes. The reference is checked
  against the standard's rate tables and hand-computed TXTIMEs; the C code against the reference.

## Rejected alternatives
- **Keeping a 4/5 entry:** no 802.11 rate uses it.
- **One receive rate (6 Mb/s) for every HT/VHT frame:** valid, but it loses the frame's modulation.
- **Modelling backoff and ACKs on success** in S2.19: beyond the rate fix; it would change every scenario's timing
  for a quantity the simulator doesn't claim.
- **#209 in a separate PR first:** S2.19's test needs the fix, and the fix is one line.

## Consequences
- **Patches** (`nix/pkgs/wmediumd/patches.nix`):
  - 0002: the codes;
  - 0003: HT/VHT rates;
  - 0004: unicast management frames follow the link (#205, ADR-088);
  - 0005: zeroed stations (#209).

  They are offered to the fork after merge (ADR-087 item 1).
- **The check phase** of the `wmediumd` package runs the rate-model unit test and the valgrind check.
- **The VM test `wmediumd`:**
  - rate control settles at the model's best rates in both 04 §4.1 meshes;
  - no frame crosses a cut link, management frames included;
  - path-loss mode works with seven stations.
- **Docs:** 07 §5.2, 08 §2.2/§2.3/§4, 12; ADR-087 is marked.
