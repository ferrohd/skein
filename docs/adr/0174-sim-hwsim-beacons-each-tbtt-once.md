# ADR-174 The simulator's hwsim beacons each TBTT once when mesh synchronisation sets the TSF back

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-088 (a fourth patch to `mac80211_hwsim`) and ADR-112's first runs (its note on
  the beacon rate); 08 §2.2, §4
- **Issue / PR:** #287

## Decision
Owner decisions while planning #287.
1. **A fourth patch to `mac80211_hwsim`** (`nix/pkgs/mac80211-hwsim/patches/0004`; GPL-2.0-only, kernel code,
   `risk:high`). Each beacon link remembers the TBTT its timer is armed for; when the callback's next TBTT works out
   the same, it arms the one after. A TSF step back then lengthens one interval by its size, as a timer that counts the
   TSF does, instead of beaconing the TBTT twice. A step back of a beacon interval or more (IBSS's TSF reset, a debugfs
   write) still aligns the next TBTT to the new TSF, as before. The patch is written to Linux's style
   (`checkpatch.pl --strict` clean but for the unknown commit of `Fixes:`, which the tarball's tree lacks) and names the
   commit it fixes; offering it to Linux is a deferred issue of its own, as #207's and #611's are.
2. **The false drift is documented, not removed.** Mesh synchronisation keeps stepping, as frames from wmediumd carry
   no receive timestamp and hwsim stamps a beacon before its wait for the medium; after the patch a step costs one
   interval up to 81 µs longer (0.04 %), and each radio's TSF falls behind over a run (08 §2.2).
3. **Beacon phases come next** (#637): every hwsim radio starts at TSF offset 0, so every node beacons at the same
   TBTT; a radio's starting offset drawn from the run's seed is #637's, in a PR of its own.
4. **The checks are as tight as the measurement allows:** each radio sends the window's whole beacon intervals or one
   more, give or take a beacon the medium delayed across either end of the window (`nix/tests/vm/beacons.py`). Idle, in
   `sim-airtime`, on both bands; under load, in `sim-traffic`, on `mesh24` while TCP fills the link. A TBTT beaconed
   twice adds one beacon to its interval.

## Why
- **The cause, read in Linux 7.4** (and 7.3.9, the same code):
  - Since 933f5bec98a1 ("wifi: mac80211_hwsim: register beacon timer by calculating TBTT", Linux 7.2), the beacon
    timer's callback works out the next TBTT from the TSF it reads when it fires (`mac80211_hwsim_beacon`), and
    `mac80211_hwsim_set_tsf` moves `tsf_offset` but not the armed timer.
  - mac80211's mesh synchronisation (`mesh_sync_adjust_tsf`) only ever sets the TSF back, by up to
    `beacon_int * 1024 / 2500` µs a step: 81 µs at 200 TU.
  - A step back between two beacons fires the timer that long before its TBTT; the callback then reads a TSF before
    the TBTT, works out the same TBTT, and beacons it again, about the step's size after the first.
  - The old code (`bcn_delta`) lengthened the next interval instead; Thomas Pedersen's "mac80211_hwsim: fix duplicate
    beacons on TSF adjust" (2013) fixed the same symptom then.
- **Why it steps in the simulator:** a frame from wmediumd carries no receive timestamp
  (`hwsim_cloned_frame_received_nl` sets no `RX_FLAG_MACTIME_*`), so mac80211 reads the TSF when it handles the
  beacon, after wmediumd's wait for the medium, its delivery and the work queue; and hwsim stamps a beacon when it
  hands it to wmediumd (`mac80211_hwsim_write_tsf`), before its own wait. That delivery jitter reads as drift; a node
  that steps back lowers the timestamps its neighbours see, which then step back too. Every radio of simhost shares one
  clock, so no step is a real drift.
- **The measurements** (saved runs of 2026-12-23 to 2026-12-30, Linux 7.3 and 7.4, each radio's beacons in its steady
  window against 200 TU):
  - 164 runs, each `mesh24` radio's median: 1.19 times as many beacons as 200 TU gives in runs of 2 nodes (146
    radios), 1.32 in runs of 3 (186), 1.61 in runs of 4 (24); some seconds held 10 beacons where 5 are due.
  - Under load, the experiment `sim-band-gain`'s TCP flow across three hops: 1.76 to 2.04 times, on every radio, those
    the flow did not cross included: nearly every TBTT beaconed twice.
  - With no peer, exactly as many: in each two-node run of the experiment `medium-backlog`, 0.99 to 1.02 times while
    the only link was cut (from 75 s to 85 s), and 1.0 to 1.6 times before and after; in its three-node run, where each
    node kept a peer through the cut, the rate stayed high.
- **Before and after the patch** (2026-12-30, Linux 7.4, each run of the unpatched hwsim beside one of the patched,
  three of each, with this ADR's checks):
  - `sim-airtime`, idle, 70–88 s, where 86 to 89 beacons are allowed: 94 to 126 on each node's band unpatched (1.07 to
    1.43 times), 87 or 88 on every one patched;
  - `sim-traffic`, `mesh24` while TCP fills the link, 40–70 s, where 145 to 148 are allowed: 231 to 273 unpatched (1.58
    to 1.86 times), 146 or 147 patched;
  - the experiment `medium-backlog`, patched (one run): 0.99 to 1.01 times on every `mesh24` radio of its four runs,
    before, during and after the cut, its three-node run included, where it no longer makes a difference whether a
    node has a peer.

  Both nodes of a run sent the same counts: they beacon at the same TBTTs (#637).
- **Why it matters:** a duplicate is a frame on the medium. It contends, and it counts in the control airtime of
  REQ-NET-06 and T11 (ADR-113): up to twice the beacons' share under load.
- **MT7916 would not do it:** mt76 sets `RX_FLAG_MACTIME_START` from the hardware's timestamp, so mesh
  synchronisation sees little drift; its firmware beacons from a template, which mac80211 rebuilds seldom, so
  `adjust_tsf` seldom runs; and its TSF steps through `offset_tsf` in hardware, whose timer counts the TSF (inferred:
  the firmware is not visible).

## Rejected alternatives
- **Re-arming the timer in `set_tsf`,** as the 2013 fix did: the beacon would go exactly at the new TBTT, but
  `set_tsf` would handle the timer from another context; the callback alone suffices, and the beacon in which the step
  falls goes up to 81 µs early.
- **Turning mesh synchronisation off** (the vendor synchronisation method, through a wpa_supplicant patch): no steps
  at all, but every sim node would advertise synchronisation method 255 in its Mesh Configuration element where real
  nodes advertise 1, and peer only with nodes that do the same.
- **Removing the false drift** (a receive timestamp on frames from wmediumd, or each frame's medium start time from
  wmediumd for both timestamps): a receive timestamp alone leaves the transmit stamp's jitter; exact timestamps take a
  wmediumd patch, a hwsim patch and a new netlink attribute, for steps that cost 0.04 % once the patch is in.
- **Documenting the duplicates** as a simulator artefact, or subtracting them from the airtime: they still contend on
  the medium, and T11's share stays wrong.

## Consequences
- **Code:** `nix/pkgs/mac80211-hwsim/patches/0004`, in the package's list; no Rust changes.
- **Tests:** `sim-airtime`'s idle check, from "at least" to the allowed counts; a new `sim-traffic` check under load;
  `nix/tests/vm/beacons.py`, which both load; every VM test runs the patched hwsim.
- **Docs:** 08 §2.2 (beacons and mesh synchronisation), §4 (`sim-airtime`, `sim-traffic`); ADR-088 and ADR-112 marked.
- **Follow-ups:** #637 (beacon phases); offering the patch to Linux (#638).
