# ADR-125 The simulator's wmediumd configuration cuts every link across bands **[Amended by ADR-130: items 1 and 2, also the pairs of a band that is down and of other channels]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-096 item 3 (no links in the configuration) and ADR-105 item 2 (the pairs left at
  wmediumd's default SNR); 08 §2.1, §2.3, §4
- **Issue / PR:** #361

## Decision
Owner decision on #361 (2026-12-24): fixed in the review stack.
1. **The configuration skein-sim writes cuts every pair of stations across bands** in `ifaces.links`: each node's
   `mesh24` with every node's `mesh5`, its own included, at the cut's SNR, −10 dB (`CUT_SNR`, ADR-107).
   - **Each pair once,** lower station index first: wmediumd mirrors a link listed in one direction only
     (`load_config`).
   - **Size:** N² links for N nodes, 2,500 at 50 nodes (about 50 kB), which the pinned fork loads at once.
2. **Nothing changes within a band.** Those pairs start at wmediumd's default SNR (30 dB) until S2.08 sets them over
   the wserver socket (ADR-105). skein-sim never sets a pair across bands, so the cut holds for the whole run, power
   events included: the stations and their links are the configuration's, and a radio made again has the same MAC.
3. **No wmediumd patch.** The frame records (ADR-112) don't change: wmediumd writes one per frame it queues, before
   any delivery and whatever its receivers.

## Why
- **The mechanism,** in the pinned fork with Skein's patches 0001–0006 and the 7.3.9 kernel:
  - **Delivery ignores the media.** `deliver_frame` (`wmediumd.c` 886–971) hands a group-addressed frame to every
    other station whose link from the sender gives at least −90 dBm (`CCA_THRESHOLD`, 908–913) and passes the error
    probability (922–934). A unicast frame goes only to the station of its receiver address, always on its own band.
    The media decide only what a frame waits for (`queue_frame`, ADR-096).
  - **The default passes.** A pair left at 30 dB (`SNR_DEFAULT`) clears both, so every beacon, ELP, OGM, flood and
    multicast frame on one band was copied to every radio of the other band.
  - **hwsim refuses each copy.** `hwsim_cloned_frame_received_nl` (`mac80211_hwsim_main.c` 6550–6581) drops a frame
    for a radio that is idle, or has no interface on the frame's channel, and returns `-EINVAL` (6608).
  - **wmediumd logs each refusal.** Its netlink error callback (`nl_err_cb`, `wmediumd.c` 1148–1157) prints
    `nl: cmd 2, seq …: Invalid argument` at `LOG_ERR`, which the unit's `-l 5` keeps. Each one is also a round trip
    into the kernel from wmediumd's one thread, and a line on the VM's serial console.
- **Measured:** the refused copies (`Invalid argument` lines) in each sim VM test's output, before the change on CI
  (run 51586628256, PR #359, 2026-12-24) and after it locally (2026-12-24).

  | VM test | Before: refused / output lines | After: refused / output lines |
  |---|---|---|
  | `sim-airtime` (2 nodes) | 7,203 / 9,047 | 202 / 2,051 |
  | `sim-power` (3 nodes) | 50,596 / 53,534 | 3,165 / 6,103 |
  | `sim-links` | 18,966 / 21,255 | — |
  | `sim-multicast` | 9,362 / 11,454 | — |
  | `sim-events` | 5,724 / 7,615 | — |
  | `sim-traffic` | 1,588 / 3,296 | — |

  - **Before:** in `sim-airtime`, about 34 a second during the CAC and 70 once `mesh5` runs; in `sim-power`, 80 to
    160 a second.
  - **After:** `sim-airtime`'s all fall in the 5 s while the containers boot.
  - **Load:** the copies loaded the machine that the tests under `nix flake check` share (#278).
  - **Length:** the scenario's clock sets it: `sim-airtime`'s script took 162 s before and 157 s after, `sim-power`'s
    416 s and 407 s.
- **The cut stops every copy, by two checks:** at −10 dB the signal is −101 dBm, under `CCA_THRESHOLD`, so
  `deliver_frame` skips the station before it sends anything; and the error probability is 1 at any SNR of 0 dB or
  less (`per.c` 142). The run's configuration sets no fading, so the SNR is the matrix's (`config.c` 837–847).
- **Data, not code** (ADR-081, ADR-087): in SNR mode the fork reads `ifaces.links` beside `medium_array` (`config.c`
  893, 977–998, mirrored at 1037–1052), and the value is ADR-107's cut.

## Rejected alternatives
- **The pairs over the wserver socket, with S2.08's links:** 2N² more requests at each setup (5,000 at 50 nodes), and
  code in the link updates for pairs the link plan doesn't hold.
- **A wmediumd patch that delivers a frame only within its sender's medium:** a new patch to keep and offer upstream,
  for what the configuration already does.
- **Rate-limiting wmediumd's error log, or a lower log level:** the copies, and their round trips into the kernel,
  would stay. A lower level would also hide wmediumd's other errors.

## Consequences
- **Code:** `testbed::wmediumd` (`WmediumdConfig::cut_links`, the file's `links`); the docs of `testbed::air`.
- **Tests:**
  - **Unit:** the exact file of three nodes; a node's own pair; a property test over 1–50 nodes that every pair
    across bands is cut once, under −90 dBm, and no pair within a band; no link update crosses bands.
  - **VM `sim-airtime`:** once both bands run on both nodes, hwsim refuses no copy.
- **Docs:** 08 §2.1, §2.3, §4; ADR-096 and ADR-105 marked.
- **Copies still refused,** all within a band (no link update crosses bands: none of `sim-power`'s 60 did):
  - to a radio whose interface is not up yet, while the containers boot;
  - to a band that is down (a `uas` node's `mesh5`), and between radios on different channels (nodes with different
    mesh names, a radar move): pairs ADR-105 leaves at the default SNR;
  - in `sim-power`, about 13 a second from node 7's crash (60 s into the run) until node 1's `node_down` (180 s), of
    a cause not yet known (#377).
