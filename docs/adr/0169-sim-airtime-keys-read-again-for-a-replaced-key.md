# ADR-169 The airtime reads a radio's keys again at once for a frame whose slot's keys open nothing, once until a frame of it opens

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-165 items 1–3 (a mismatch is no longer always held to 100 ms)
- **Issue / PR:** #612

## Decision
Owner decisions while planning #612.
1. **Keys that open nothing are read again at once:** when a protected frame's slot (ADR-165 item 1: its
   transmitter's key of its receiver, or of no station for a group, with its Key ID) holds keys as last read but none
   opens the frame (`key-mismatch`), and no read has been made for that slot since a frame of it last opened, the
   transmitter's keys are read again at once, however soon after the last read.
2. **Once:** a read made for a frame whose slot holds keys marks the slot. While it is marked, a frame of it that
   still opens nothing waits for `REREAD_AFTER` (100 ms) since the last read, as before. A frame of the slot that
   opens clears the mark, so the slot's next replacement gets another read at once.
3. **Unchanged:** ADR-165's read at once for a missing key, the first read, a failed read waiting as long as a good
   one, and a frame that stays closed counting as `undecrypted` with its problem logged.

## Why
- **#612's premise does not hold:** the kernel never replaces a key in place in Skein's mesh. It goes old key, then
  none, then new key (Linux 7.3.9, wpa_supplicant 2.12.2):
  - a pairwise key is installed once per kernel station (`mesh_mpm_plink_estab`, `mesh_mpm.c:918-935`), and the
    survivor's old station, with its keys, is deleted first: 255 ms after the peer's CLOSE (`dot11MeshHoldingTimeout`,
    04 §4.1), at the new instance's first SAE commit after a crash (`sae_sm_step`, `ieee802_11.c:1588-1596`), or when
    the peer has been silent past `mesh_max_inactivity`; a short cut changes nothing;
  - a node's own group key is installed once per mesh join (`mesh_rsn.c:200-229`), and a mesh leave frees every key
    first (`net/mac80211/mesh.c:1227-1229`); a rebooted node's radios are new, with the same names and addresses.
- **So a mismatch comes from the cache alone,** when the last read was made before the old key went. ADR-165's
  100 ms let it read again at once unless the radio had been read less than 100 ms before the new key's first frame,
  which needs two coincidences: the gap from the old key's deletion to the new key's first frame under 100 ms (only
  after a crash, measured at 210–250 ms in #278), and a read of the same radio for another frame just before the
  deletion. For a rebooted node's own keys the gap is seconds.
- **The evidence:** no `key-mismatch` and no `undecrypted` frame in about 758 saved runs and CI logs of 2026-12-23 to
  2026-12-30, about 9 crash cycles among them that hold the old peering when the new one comes (#612's comment).
- **Why fix it anyway:** a node-churn at 50 nodes (S2.14, S2.15), where several neighbours of one radio make their
  peerings again within a few hundred ms, makes the coincidence more likely (an estimate: about 0.2 % of the
  survivors' peerings), and the rule is ADR-165's for the other closed frame: one read at once, then the throttle.
- **The bound:** a read at once for a slot needs a frame of it to have opened since the last one made for it, so a
  radio reads at once at most once for each replacement of a slot's key.
- **The same practice elsewhere:** clients of JSON Web Key Sets that refetch once when a token's signature fails
  (Microsoft.IdentityModel's `JsonWebTokenHandler`, as on an unknown key ID), with a cooldown after.

## Rejected alternatives
- **inotify on each radio's `keys` directory, with each slot's retired keys kept** (debugfs numbers a key's directory
  once, `debugfs_key.c:326`): exact, with no throttle, and frames still in flight under an old key would open; but a
  new mechanism (watches that follow radios made again at each power event, the queue's overflow), about a day, for a
  race no run has shown.
- **The plaintext at the source:** a Skein patch to hwsim, which encrypts each frame itself, could put its first bytes
  before encryption, or its key's identity, into what wmediumd records, so the airtime would read no keys at all;
  a kernel patch (`risk:high`), a new record format and ADR-112 and ADR-113 reworked, days.
- **Each slot's retired key alone:** it would open frames in flight under an old key recorded after a read dropped
  it, a case of its own that also needs a read in the gap; not this issue.
- **A documented limit** (#612 allowed it if no run showed the race): the fix is as small, and the rule is then one
  for every closed frame.

## Consequences
- **Code:** `testbed::airtime::keys`: `Reread::Replaced`; each radio's `Read` keeps the slots `checked` and clears
  one when a frame of it opens.
- **Tests:** the decision's table (the mismatch rows); a key replaced just after a read opens its first frame; keys
  that still open nothing after the read made for them wait 100 ms; a slot whose frame opened is read again at once
  for its next replacement; the existing tests unchanged; the VM tests `sim-airtime` and `sim-power`.
- **Docs:** `keys.rs`'s module doc; ADR-165 is marked. 08 §2.6 gives no timing and stays.
