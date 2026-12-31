# ADR-101 The simulator's link budget: log-distance per band, wmediumd's noise level, shadowing per link, `sim-rng-v1` **[Amended by ADR-102: item 6; ADR-107: the events' attenuation and interference; ADR-195: item 5, the purpose `draw` and a score]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** — (settles how 08 §2.2's models compute an SNR); 08 §2.2; 12 §5 (S2.06, S2.08)
- **Issue / PR:** #33 (S2.07)

## Decision
Owner decisions while planning S2.07.
1. **The link budget,** per band and direction, is Mininet-WiFi's log-distance model (ADR-049):

   ```text
   path loss = FSPL(1 m, f) + 10·n·log10(max(d, 1 m) / 1 m),   FSPL(d, f) = 20·log10(4π·d·f / c)
   received  = (P_tx + G_tx − L_tx) − (path loss + σ·z) + (G_rx − L_rx)
   SNR       = received − (−91 dBm), over 20 MHz (ADR-087), rounded to whole dB (halves away from zero)
   ```

   - **Geometry:** d is the 3-D distance between the antennas (points and heights, flat ground); antennas nearer
     than the 1-m reference distance count as 1 m apart. f is the frequency the link uses: `mesh24`'s channel, or the
     primary of `mesh5`'s pair.
   - **Model:** n and σ are the band's, from the scenario or 08 §2.2's placeholders (ADR-091).
   - **Power:** P_tx is the node's own TX power formula (05 §2.3), as radiod applies it, whole dBm.
   - **Losses:** L is each node's declared feed loss, in full on both ends. The formula's 3-dB cap limits what it
     counts for regulation, not what the cable loses.
2. **The noise level is wmediumd's `NOISE_LEVEL`,** −91 dBm (`wmediumd.h` of the pinned fork), also Mininet-WiFi's
   `noise_th`. wmediumd hands hwsim each frame's signal as SNR + `NOISE_LEVEL`, so the RSSI a node sees is the received
   power computed here, and `mesh_rssi_threshold` (−80/−82 dBm, 04 §4.1) acts on it as on hardware.
3. **`card_max` in the simulator is what the node's radio reports** over nl80211, as radiod reads it on hardware
   (05 §2.3); hwsim reports the regdb's limit. The budget takes it as an input: S2.08 reads it from the testbed's
   radios. `skein-sim check --links` has no radios, so it applies no card limit and says so. With etsi's defaults the
   EIRP term binds first either way; a band only the card limits (the ham profiles' `mesh5`) is shown as known at run
   time.
4. **Shadowing: one standard normal z per pair of nodes, fixed for the run,** X = σ·z. The same in both directions
   and on both bands (each scaling it by its σ). It does not follow the nodes as they move: spatially correlated
   shadowing needs a decorrelation distance, which calibration (HW-M2) can provide.
5. **`sim-rng-v1`, the simulator's seeded random numbers** (S2.06 reuses them):

   ```text
   key     = SHA-256(b"skein-sim-rng-v1" ‖ 0x00 ‖ purpose ‖ 0x00 ‖ run seed, u64 LE ‖ parts)
   words   = ChaCha20 keystream (RFC 8439; key, nonce = 12 zero bytes, counter from 0), LE u32
   uniform = ((word₁ >> 11) · 2^32 + word₂) · 2^−53, in [0, 1)
   normal  = √(−2 ln(1 − u₁)) · cos(2π u₂)   (Box–Muller, first value)
   ```

   Purpose `shadowing`, parts = the link's two node IDs, lower first. Each draw has its own stream, so a link's draw
   depends only on the seed and its two nodes, not on the size of the run or the order of draws.
6. **One model per band for every link, airborne ones included.** For a `uas` relay at 120 m, n = 3 loses about
   126 dB at 700 m (−10 dB SNR with etsi's defaults), where an air-to-ground line of sight is close to free space
   (about 97 dB, +19 dB). 08 §2.2 documents it, and #236 proposes air-to-ground models for the owner to decide.
7. **`skein-sim check --node-config DIR --links`** prints every link at t = 0: band, direction, received power, SNR.

## Why
- **The model the plan names** (08 §2.2, ADR-049), with its parameters where ADR-091 put them; Mininet-WiFi's
  `int()` truncations and its 0.1-m floor are not ported, since they are artefacts, not physics.
- **The noise level:** any other value would make the RSSI a node reports differ from the power computed, and with
  it every RSSI threshold. −91 dBm is the thermal noise over 20 MHz (−101 dBm) plus a 10-dB noise figure.
- **Shadowing per link:** path loss is reciprocal, and so is an obstruction. Mininet-WiFi draws once per interface,
  which gives every link of a node the same offset; a draw per update would make static links flap.
- **`sim-rng-v1`:** ChaCha20 and SHA-256 are already in the workspace (chan-seq, ADR-078); `rand_distr` promises the
  same output only within a patch series, short of ADR-081's requirement. Box–Muller uses `ln`, `sqrt` and `cos`:
  the golden vectors hold them to 1e-12, and the SNR is rounded to a whole dB.

## Rejected alternatives
- **Shadowing per link and band:** a link could be good on one band and bad on the other by chance alone.
- **Spatially correlated shadowing (Gudmundson):** needs a decorrelation distance the plan does not have (3GPP TR
  38.901 gives 37–50 m outdoors).
- **Mininet-WiFi's draw per interface:** not a property of links.
- **No card limit in the simulator, or a constant:** the radio reports it, as on hardware.
- **`rand` with `rand_distr`:** see Why.
- **Free space for links with a `uas` end now:** a new modelling decision without data; left to the follow-up.

## Consequences
- **Code:** `skein_sim::link` (the budget, the shadowing draw, the table at t = 0) and `skein_sim::random`
  (`sim-rng-v1`); `skein-common`: `Dbm − Dbm → Db`; `Seed: From<u64>`.
- **Tests:** hand calculations, the vectors of the independent reference `tools/link-budget-reference` (kept equal by
  `checks.rust-fixtures`), properties (farther never receives more, reciprocal draws), `check --links` on a scenario.
- **Placeholders:** with 08 §2.2's placeholders, a 150-m link gives about 7 dB on `mesh24` and −2 dB on `mesh5`:
  calibration (HW-M2) decides how far a link reaches.
- **12:** S2.06 reuses `sim-rng-v1`; S2.08 reads each radio's `card_max` and sets these budgets in wmediumd.
- **Docs:** 08 §2.2.
