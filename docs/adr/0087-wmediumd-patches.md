# ADR-087 Skein's patches to the wmediumd fork: one-way SNR, HT/VHT rates, no Block Ack **[Amended by ADR-088: item 5; ADR-089: item 3; ADR-112: a sixth patch, frame records; ADR-129: a seventh patch, hwsim's socket; ADR-136: an eighth patch, the medium's tries; ADR-204: an eleventh patch, a gray link]**

- **Status:** Accepted
- **Date:** 2026-12-19
- **Amends / supersedes:** amends ADR-063 (the wmediumd fork is packaged with Skein's patches, not as is); 07 §5.2,
  08 §2.2/§2.3; 12 §5 (new tasks S2.18, S2.19; S2.07, S2.08)
- **Issue / PR:** #199 (S2.18), #198 (S2.19), #202

## Decision
Owner decisions on #198 and #199, after the S1.11 VM test showed how the pinned fork (`63e9fc9`) models links.
1. **Skein patches the fork.**
   - **Where:** `nix/pkgs/wmediumd/patches/`. Each patch is a commit on top of the pin, exported with
     `git format-patch`, listed in `patches.nix` and applied without fuzz.
   - **Licence:** GPL-2.0-or-later, as the fork.
   - **Upstream:** once merged here, each patch is offered to the fork. A version bump drops the patches the fork has
     taken.
2. **One-way SNR update** (#199, task S2.18).
   - A new wserver message `ONE_WAY_SNR_UPDATE` (request type 25, reply 26) sets the SNR of `from` → `to` only. It
     has the layout of `SNR_UPDATE`.
   - `SNR_UPDATE` is unchanged: it still sets both directions, so Mininet-WiFi's client keeps working.
3. **HT/VHT rates** (#198, task S2.19).
   - **What the patch reads:** wmediumd reads `HWSIM_ATTR_TX_INFO_FLAGS` for each attempt: HT or VHT MCS, number of
     streams, 20/40 MHz, short guard interval.
   - **Error probability:** from the MCS's modulation and coding rate (IEEE 802.11-2020). The fork's error model gains
     256-QAM and the free distances of the 4/5 and 5/6 codes, which its `per()` lacks.
   - **Airtime:** from the MCS data rate with the HT-mixed or VHT preamble.
   - **Receive rate:** the kernel takes only legacy receive rates, so a delivered frame carries the legacy rate with
     the same modulation and coding.
4. **SNR convention.** The SNR skein-sim sends wmediumd is measured over a 20 MHz noise bandwidth. For each frame,
   wmediumd subtracts:
   - 10·log10(width / 20 MHz) for its channel width;
   - 10·log10(streams) for its number of spatial streams (the power is split; no MIMO gain is modelled).
5. **No Block Ack sessions in the simulator** until hwsim reports A-MPDU status.
   - **The cause:** mac80211_hwsim never sets `IEEE80211_TX_STAT_AMPDU`, so minstrel_ht drops every status report once
     a Block Ack session starts, and the rate freezes.
   - **Now:** the S2.19 patch makes wmediumd drop ADDBA requests. hwsim sends every frame on its own anyway, so nothing
     else changes.
   - **Later:** the hwsim fix goes upstream into Linux (#202). Once `linux-skein` carries it, the drop goes.

## Why
- **Rates (#198).** In the S1.11 measurement (5 GHz HT20, SNR 40 dB, iperf3 TCP) an HT mesh through wmediumd stayed at
  VHT-MCS 1 and carried 7 Mb/s.
  - **Block Ack freeze:** traffic that is never aggregated (AC_VO), or a wmediumd that drops ADDBA requests, reached
    VHT-MCS 7 at 34 Mb/s.
  - **Legacy mapping:** the remaining cap comes from wmediumd treating MCS n as legacy rate n, where VHT MCS 8–9 and
    every 2-stream rate always fail.
  - **Why it matters:** batman V's link costs come from rate control. Without these fixes, a strong link and a marginal
    one look alike in the simulator (T3, T15).
- **One-way links (#199).**
  - `SNR_UPDATE` writes both directions, but the scenarios have per-node antenna gains and `jam_band` (08 §2.4), which
    make A→B differ from B→A.
  - Only the configuration file can give a link two SNRs, and only at start.
- **The SNR convention** gives S2.07 one definition to compute against, and makes 40 MHz and 2-stream frames need
  about 3 dB more each, as on hardware.

## Rejected alternatives
- **Accept and document:** the simulator would compare routing on link costs that barely follow the SNR.
- **Legacy-only meshes in the simulator:** rates would follow the SNR, but the simulated configuration would differ
  from 04 §4.1 (HT40/HE).
- **Patching hwsim in `linux-skein` now:** kernel code (`risk:high`) against ADR-082's stock kernel, for a fix that
  belongs upstream (#202).
- **Changing `SNR_UPDATE` to one direction:** would break Mininet-WiFi's client and any other existing one.
- **SNR as given for every frame:** 40 MHz and 2-stream rates would come out about 3–6 dB too optimistic.

## Consequences
- **New tasks** (12 §5, M1b):
  - S2.18: the one-way SNR update. This ADR lands with it.
  - S2.19: HT/VHT rates and the ADDBA drop.
  - S2.08 depends on both; S2.07 computes SNR per direction with the 20 MHz convention.
- **Packaging:** `nix/pkgs/wmediumd/patches.nix` lists the patches; `LICENSES/GPL-2.0-or-later.txt` and a `REUSE.toml`
  entry cover them.
- **The VM test `wmediumd`** checks each patch.
- **Open:** #205. Unicast management frames cross links of any SNR (measured while writing the S2.18 test); fix in
  S2.19, a separate patch, or document.
- **Docs:** 07 §5.2, 08 §2.2/§2.3, 12; ADR-063 is marked.
