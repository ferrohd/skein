# ADR-131 Skein's cfg80211 accepts a mesh point's IGTKs, which Linux 7.3 refuses, until a stable kernel has the fix

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** ADR-109 items 1, 2 and 4 (a second patch in Skein's cfg80211, sent upstream); ADR-082
  item 2 (the series bump's N17 re-checks look for the fix upstream); 04 §3, §4.1; 07 §5.1, §5.2; 08 §4; 10 N17.
  risk:high
- **Issue / PR:** #366 (found while instrumenting #278; beacons: #391)

## Decision
Owner decision on #366 (2026-12-24): carry the fix and send it upstream.
1. **The patch** (GPL-2.0-only, kernel code, `risk:high`):
   `nix/pkgs/cfg80211/patches/0002-wifi-cfg80211-allow-IGTK-key-indexes-on-mesh-points.patch`.
   - **What it changes:** `cfg80211_valid_key_idx()` (`net/wireless/util.c`). On a mesh point, group key indexes 4
     and 5 (IGTK) are valid again when the wiphy supports a BIP cipher, as on an AP interface. That holds for the
     node's own IGTK, for TX (no MAC address), and for each peer's, for RX (the peer's address).
   - **What it keeps:** BIGTK indexes (6, 7) stay refused on a mesh point; IBSS keeps indexes 0–3.
   - **Where that applies:** every key command checks this function: `NEW_KEY`, `GET_KEY` (wpa_supplicant reads the
     IGTK's IPN for the peering) and `DEL_KEY`.
   - **Size and style:** 5 lines added, 2 removed, in Linux's style. `checkpatch.pl --strict` against 7.3.9 warns only
     that it cannot find commit `8ff047b9c7b2`, as the tree it ran in has no history.
2. **In Skein's cfg80211** (ADR-109): applied after 0001, without fuzz. So Skein nodes, simhost and every VM test
   that boots linux-skein get it.
3. **Sent upstream by the owner.**
   - **The form:** the file is `git format-patch` output for linux-wireless: subject `[PATCH wireless] wifi:
     cfg80211: allow IGTK key indexes on mesh points`, with `Fixes: 8ff047b9c7b2 ("wifi: cfg80211: clarify and
     tighten key checks")`, `Cc: stable@vger.kernel.org` and the owner's `Signed-off-by`.
   - **Where it applies:** to 7.3.9, and to Linux master (2026-12-24) with an offset and no fuzz.
4. **Dropped once the booted kernel has the fix** (a 7.3.y stable backport, or a later series).
   - A kernel that already has the same change fails the build, as the patch no longer applies.
   - A different fix may still let the patch apply, so the series bump's N17 re-checks look for it upstream (ADR-082
     item 2), and so does each point release that touches `net/wireless/util.c`.
5. **Nothing else changes:** wpa_supplicant (ADR-084) and the mesh settings (04 §4.1: `ieee80211w=2`,
   wpa_supplicant's default group management cipher BIP-CMAC-128) stay as they are.

## Why
- **The cause is a Linux 7.3 regression.**
  - **Up to 7.2:** `cfg80211_valid_key_idx()` limited a group key's index by what the wiphy supports, whatever the
    interface type: 0–3, up to 5 with a BIP cipher, and up to 7 with beacon protection. A group key for RX (with a
    MAC address) also needed `WIPHY_FLAG_IBSS_RSN`, which mac80211 sets for drivers without `set_key` (hwsim), and
    which mt76 sets too.
  - **From 7.3:** commit `8ff047b9c7b2` (v7.3-rc1) checks per interface type. A mesh point gets
    `return key_idx < 4; /* no support for IGTK/BIGTK (yet?) */`, for TX and for RX. The commit's message lists what
    it allows per type but does not mention a mesh IGTK.
  - **Upstream:** Linux master still has it (2026-12-24), and there is no report on linux-wireless.
  - **mac80211 still implements BIP on mesh points.** It marks mesh keys for RX of management frames, takes a
    group-addressed robust frame's key from the sender's per-peer keys by the MMIE's key ID, and protects the frames
    it sends with the default management key.
- **What it did to Skein's mesh** (`ieee80211w=2`):
  - **The refusals:** wpa_supplicant installs the own TX IGTK (`key_idx=4`, no address) and each peer's RX IGTK
    (`key_idx=4`, the peer's address), and the kernel refuses both: `nl80211: kernel reports: key setting validation
    failed`. Reading the IGTK's IPN fails too: `Failed to get current TX sequence for a key (link_id=-1 idx=4)`.
  - **Where it was seen:**
    - in a `sim-reboot` run of #278: 24 refusals and 18 failed reads;
    - in the VM test `wpa-supplicant` without the patch (2026-12-24): on each of the four mesh interfaces, two
      refusals and one failed read. mac80211 then held only CCMP keys: the own MGTK, and the peer's MTK and MGTK.
- **The effect is a lost frame, not a lost guarantee.**
  - **Unicast robust management frames** stay protected by the pairwise key, and data frames by the MTK and MGTKs.
  - **Group-addressed robust management frames** leave without an MMIE, and peers that use MFP drop them. One is the
    mesh channel switch announcement, an action frame that a node broadcasts when it moves after a radar (04 §4.4).
    - In the VM test without the patch, B dropped one frame from A when A's radar moved it to channel 44: B's
      `rx drop misc` for A went from 0 to 1.
    - B still followed, because A's beacons carry the announcement too. A radar move spread by beacons alone.
  - **No integrity is lost against outsiders.** A group-addressed robust action frame without an MMIE is dropped, and
    so is one with an MMIE for an IGTK the receiver does not have. So nobody, outsider or peer, could inject one.
  - **Beacons are unprotected either way.** wpa_supplicant's mesh distributes no BIGTK, and mac80211 protects AP
    beacons only. A forged beacon is a separate risk (#391).
- **With the patch,** each node holds its own IGTK and each peer's, at key index 4, BIP-CMAC-128. After A's radar, B's
  copy of A's IGTK verified a frame with a new IPN: the announcement (VM test `wpa-supplicant`, 2026-12-24). The test
  has A move its `mesh24` instead (`CHAN_SWITCH`, as wpa_supplicant's DFS does): in ETSI, hostapd picks the radar
  move's channel at random among all (`DFS_ANY_CHANNEL`), and a DFS one makes A restart its mesh for a CAC, with new
  keys and no announcement (seen in CI, 2026-12-24).
- **This form of the fix:**
  - It matches how cfg80211 already treats an AP's IGTK (`cfg80211_igtk_cipher_supported()`).
  - Since `8ff047b9c7b2`, a mesh point's per-peer group keys no longer depend on `WIPHY_FLAG_IBSS_RSN`, so its
    peers' IGTKs do not either.
  - BIGTK has no user on a mesh point, and IBSS has no MFP in mac80211, so it leaves both alone.
  - It is the smallest change that upstream can take as a fix, with `Fixes:` and `Cc: stable`.
- **Carried, not only sent:** a stable backport takes weeks at best. Skein's cfg80211 already exists (ADR-109), so the
  fix costs one patch and nothing in the build.

## Rejected alternatives
- **wpa_supplicant skipping the mesh IGTK** (a hostap patch): it would silence the error, not restore BIP. Group
  frames would still leave unprotected and be dropped by the peers.
- **`ieee80211w=1` or `0`:** REQ-NET-08 requires PMF (`2`), and neither helps. With `1`, wpa_supplicant installs the
  same IGTKs. With `0`, it installs none, but still marks every SAE peer as using MFP (`mesh_mpm.c`), so peers still
  drop the announcement, and unicast management frames lose their protection too.
- **Another group management cipher** (BIP-CMAC-256, BIP-GMAC-128/256): cfg80211 refuses the key index, not the
  cipher, and every IGTK uses index 4 or 5.
- **Waiting for upstream without carrying it:** until a 7.3.y backport, every radar move would spread by beacons only.
- **Reverting `8ff047b9c7b2`:** a larger change. It would reopen the corner cases the commit closed, and upstream
  would not take it as a fix.
- **Our own kernel build with the patch** (`kernelPatches`): ADR-082's cost, for a change to one module that Skein
  already builds.

## Consequences
- **Nix:**
  - `nix/pkgs/cfg80211` applies 0002 after 0001.
  - The comments of the package scope and of `nixosModules.linux-skein` name both patches.
- **Licence:** `REUSE.toml` already marks `nix/pkgs/cfg80211/patches/**` GPL-2.0-only; its comment now names both
  patches.
- **Tests:** the VM test `wpa-supplicant` checks three things:
  - no key is refused on either mesh;
  - each node holds its own IGTK and its peer's, at key index 4, BIP-CMAC-128 (mac80211's debugfs);
  - after A moves its `mesh24` (`CHAN_SWITCH`), A's own IGTK has sent a new IPN, and B's copy of it has verified one:
    the announcement.

  Without the patch the first check fails (2026-12-24).
- **Simulator:** sim nodes now install IGTKs too. The airtime decryption reads CCMP keys only (ADR-113), so it does
  not change. The group-addressed robust frames that peers used to drop now carry an 18-octet MMIE.
- **Upstream:** #396 tracks the owner's submission, the stable backport and the patch's removal.
- **Docs:**
  - 04 §3 (no longer "exactly one local kernel patch") and §4.1 (what PMF protects);
  - 07 §5.1, §5.2; 08 §4; 10 N17; the plan's README;
  - ADR-109 and ADR-082 are marked.
