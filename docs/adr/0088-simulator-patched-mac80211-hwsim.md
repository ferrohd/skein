# ADR-088 The simulator runs a patched mac80211_hwsim that reports A-MPDU tx status **[Amended by ADR-139: a second patch, frames through mac80211's TXQ scheduler; ADR-164: item 2, a failed frame without a Block Ack; a third patch, short frames from wmediumd; ADR-174: a fourth patch, each TBTT beaconed once]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-087 item 5 (no ADDBA drop in wmediumd); 07 §5.2, 08 §2.1/§2.2; 12 §5 (new task
  S2.20; S2.19, S2.08)
- **Issue / PR:** #202 (S2.20)

## Decision
Owner decisions while planning S2.19, after measuring the real 04 §4.1 mesh (SAE, PMF, HT40) through wmediumd.
1. **A patched `mac80211_hwsim`, for the simulator only.**
   - **The package:** `nix/pkgs/mac80211-hwsim` builds the module from the source of the kernel it targets, plus
     Skein's patch.
   - **Install:** to `updates/`, the batman-adv pattern of ADR-082, so it shadows the in-tree module.
   - **Where it loads:** systems that set `skein.hwsim.enable` (simhost, from S2.01, and the VM test `wmediumd`).
     `skein.enable` does not set it, so Skein nodes and their images are unchanged.
2. **The patch** (GPL-2.0-only, kernel code, `risk:high`).
   - hwsim sends every frame on its own, also those mac80211 hands it for an A-MPDU. For such a frame it now reports a
     one-frame A-MPDU: `IEEE80211_TX_STAT_AMPDU`, `ampdu_len` 1, and `ampdu_ack_len` 1 if the frame was acked.
   - This is what drivers that send MPDUs singly do (mt76). It applies to both hwsim's own medium and the wmediumd
     path.
3. **No ADDBA drop in wmediumd.** This withdraws ADR-087 item 5's workaround, so Block Ack sessions work in the
   simulator as on hardware.
4. **Not offered to Linux for now** (owner decision; tracked in #207). The patch is written to Linux's style (`checkpatch.pl --strict`
   clean) and the package goes once a kernel `linux-skein` uses carries an equivalent fix.

## Why
- **The ADDBA drop cannot work in Skein's mesh.** Block Ack is a robust action category, so with PMF
  (`ieee80211w=2`) its frames are encrypted, and wmediumd cannot read their category.
  - **Captured on `hwsim0`** during a Block Ack session: the only action frames in clear were mesh peering frames
    (category 15). The other unicast action frames were protected.
  - **Inferred from size:** four of the protected frames were 52 bytes, the size of an ADDBA request or response with
    the extension element under CCMP.
- **The freeze is in hwsim, not in the medium.** Without the patch, rate control took a few status reports in all and
  stayed at its first rates, on both media. Measured on the real `mesh24` configuration through wmediumd at 40 dB SNR,
  iperf3 TCP for 15 s:
  - stock hwsim: HT MCS 0, 0.98 Mb/s;
  - patched hwsim: HT40 SGI MCS 7, 11.3 Mb/s. wmediumd's legacy rate model caps the rest until S2.19.
- **Simulator only.** Nodes never load hwsim, and ADR-082 keeps their kernel stock; an out-of-tree module for simhost
  changes nothing on them.

## Rejected alternatives
- **Patching `linux-skein`:** every image would change, for a module the nodes never load, against ADR-082's stock
  kernel.
- **Dropping ADDBA frames in wmediumd by length:** a guess on encrypted frames, which could hit other action frames.
- **Moving all simulated traffic to AC_VO**, which is never aggregated: distorts QoS (T13).
- **Accepting the freeze:** the simulated mesh would run at the lowest MCS, about 1 Mb/s per link.

## Consequences
- **New task S2.20** (#202): the package, the NixOS module `nixosModules.mac80211-hwsim` (`skein.hwsim.enable`) and
  the VM test.
- **S2.19** depends on S2.20, drops the ADDBA item and adds #205 (unicast management frames follow the link). S2.08
  depends on S2.18–S2.20.
- **The VM test `wmediumd`:**
  - The loaded hwsim is the out-of-tree one: from `updates/`, tainted `O`.
  - In an HT mesh, rate control takes status for every frame under a Block Ack session, through wmediumd and on hwsim's
    own medium. Measured: 10 004 reports in 10 s, and 174 285 in 5 s, against 1–2 unpatched.
- **The test's other subtests run a legacy mesh until S2.19.** wmediumd hands the kernel an HT rate index as a legacy
  receive rate. Once rate control works, it can reach 2-stream MCS 12–15 where the medium does not fail them
  (error-probability mode), and the kernel then drops every such frame: past the band's 12 legacy rates. That is #198's
  receive-rate bug, which S2.19 fixes.
- **A kernel bump** rebuilds the module from the new source. The patch applies without fuzz, so a hwsim change fails
  the build.
- **Docs:** 07 §5.2, 08 §2.1/§2.2/§4, 12; ADR-087 is marked.
