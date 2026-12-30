# ADR-165 The airtime reads a radio's keys again at once for a frame whose key is missing, once until a read finds it **[Amended by ADR-169: items 1–3, keys that open nothing read again at once]**

- **Status:** Accepted
- **Date:** 2026-12-27
- **Amends / supersedes:** amends ADR-113 item 2 (*When keys are read*) and its *Why* (*Read again on a miss*)
- **Issue / PR:** #565

## Decision
Owner decisions while planning #565.
1. **A missing key is read at once.** A protected frame's key is its transmitter's key of the frame's receiver (of no
   station for a frame to a group) with the frame's Key ID. When it is not among the keys as last read, and no read has
   missed it since a read last found it, the transmitter's keys are read again at once, however soon after the last
   read.
2. **Once:** a read made for a frame's key that does not find it marks the key missed. Until a read finds it, a frame
   that needs it waits for `REREAD_AFTER` (100 ms) since the last read, as before. A read that finds a key clears its
   mark, so a peering made again gets one more read at once.
3. **Unchanged** (ADR-113 item 2):
   - the keys are read the first time a radio's frame needs them;
   - when keys in a frame's slot are there but none opens it (`key-mismatch`), they are read again at most every
     100 ms;
   - a failed read waits as long as a good one;
   - a frame that stays closed counts as `undecrypted`, and its problem is logged.
4. **A peering made again under its old, still-read key** (`key-mismatch` for up to 100 ms after a peer's reboot) is a
   follow-up, #612.

## Why
- **The miss** (CI, PR #561, run 51948934367, `vm-sim-airtime`): "airtime records with problems kind=key-missing
  count=2 … skein-4-mesh24 has no key KeyId(0) for 02:73:00:01:00:24". A frame of node 4's under its group key had its
  keys read; its pairwise key with node 1 came less than 100 ms later, and its two ELP probes to node 1 counted
  `undecrypted`, so "nothing undecrypted" failed.
- **One read finds the key:** a key is in debugfs before its first frame (Linux 7.3.9, wpa_supplicant 2.12.2).
  - mac80211's `ieee80211_key_link` makes a key usable, then adds its debugfs directory
    (`ieee80211_debugfs_key_add`), under the wiphy's mutex, before the netlink request that installs it returns
    (`net/mac80211/key.c`, :943-946).
  - wpa_supplicant's `mesh_mpm_plink_estab` installs the pairwise key, then the peer's group keys, each waiting for the
    kernel's answer, and only then sets the peer link established (`wpa_supplicant/mesh_mpm.c`, :908-963).
  - mac80211's mesh sends a peer unicast data only through a link in that state: path selection and `mesh_nolearn`
    take no peer that isn't (`net/mac80211/mesh_hwmp.c`).
  - skein-sim sees a frame only after mac80211 sent it and wmediumd recorded it, so the frame's key is in debugfs by
    then, unless it was removed since.
- **The same failure elsewhere:** clients of JSON Web Key Sets meet a token signed with an unknown key ID. Those that
  throttle refetches for all IDs together (jose's `cooldownDuration`, keyfunc's `RefreshUnknownKID`,
  Microsoft.IdentityModel's `RequestRefresh`) reject a key ID that appears within the cooldown, as the ring did.
  jwks-rsa refetches at once for each unknown ID; DNS caches a miss for each name (RFC 2308 §5). The ring does both:
  a read at once for each key, then the throttle for that key.
- **The cost stays bounded:** each read at once needs a key that no read has missed since one last found it, so a
  radio reads at once at most once for each key its frames need, plus once each time a key comes back.

## Rejected alternatives
- **Holding a frame until the next read is allowed** (#565's other option): a held frame must copy its record (a frame
  borrows the receive buffer), the loop needs a timer and the held frames a drain at the stop, and given the order
  above the read at once always finds the key.
- **inotify on each radio's `keys` directory** (`debugfs_create_dir` → `fsnotify_mkdir`): exact, and it would see a
  key replaced too (#612), but a new mechanism: watches per radio across power events, the queue's overflow, and not
  tried on debugfs here.
- **No throttle for a missing key:** a frame whose key is gone for good, a peer removed while its frames were in
  flight, would read the keys at every frame.

## Consequences
- **Code:** `testbed::airtime::keys`: a frame's `Slot`, why it stayed closed (`Closed`), the decision with its reason
  (`Reread`), and each radio's `Read` keeps how it ended and the slots missed.
- **Tests:** the decision's table; the issue's case; a key still missing after its read waits 100 ms; a key found,
  then missing, is read again at once; the existing tests unchanged; the VM test `sim-airtime`.
- **Docs:** `keys.rs`'s module doc; ADR-113 is marked. 08 §2.6 gives no timing and stays.
