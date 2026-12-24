# ADR-130 The simulator's wmediumd configuration cuts every link skein-sim never sets, each with its reason

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-125 items 1 and 2 (what the configuration cuts, and what it leaves within a
  band) and ADR-105 item 2 (the pairs left at wmediumd's default SNR); 08 §2.1, §2.3, §4
- **Issue / PR:** #377

## Decision
Owner decisions on #377 (2026-12-24).
1. **The configuration cuts every pair of stations skein-sim never sets,** at the cut's SNR, −10 dB (`CUT_SNR`), each
   pair once with its reason as the link's comment (`(1, 3, -10), # band-down`). The reasons (`Cut`), checked in this
   order:
   - **`across-bands`:** the two radios are on different bands, a node's own two too (ADR-125);
   - **`band-down`:** either radio's band is down: a `uas` node's `mesh5`, or a band the image or the node's
     settings keep down. The radio exists, so it is a station (ADR-096 item 2), but the node makes no interface on
     it;
   - **`other-channel`:** both bands run, on different channels, as with nodes whose mesh names give different `mesh5`
     pairs.
2. **One source for both sides.** Whether a band runs, and its channel, are the run's link plan's
   (`LinkPlan::channels`), fixed for the run. skein-sim sets exactly the other pairs over the wserver socket: both
   directions of every pair of radios whose bands run on one channel (ADR-105). The two sets don't overlap and together
   cover every pair.
3. **A budget that is no finite number is cut by the link updates, not by the file.** Where the tracks put the nodes
   decides it, so it can come and go during a run. While it lasts, its direction is set to the cut's SNR, as an
   event's cut or an off node's links are (ADR-107, ADR-108). Before, it was skipped: it kept its last SNR, or the
   default 30 dB.
4. **What is left is documented, not cut:**
   - **The boot:** copies to radios whose node has not joined yet, and during wpa_supplicant's full scan of 2.4, 5 and
     6 GHz before its join, about 100 to 200 a node. `scan_freq` (S3.04, #47) narrows the scan.
   - **A radar move:** the plan's channels don't follow it. A node whose `mesh5` leaves its planned channel keeps its
     pairs at their budgets, so until its peers follow, hwsim refuses the copies between them. Accepted: 69 in about
     7 s after `sim-events`' radar.
   - **EBUSY every 2 s:** `nl: cmd 1, …: Device or resource busy` is wmediumd's re-registration (`reregister_cb`).
     hwsim answers it with `-EBUSY` while wmediumd is registered. Harmless.
   - **`sim-power`'s ~13 a second:** a `mesh24` radio going deaf, on and off. That's #388. wmediumd acknowledging
     frames hwsim refused is #389.

## Why
- **The mechanism is ADR-125's:** `deliver_frame` ignores the media and the channels, a pair at the default SNR passes
  its −90 dBm (`CCA_THRESHOLD`), and hwsim refuses each copy to a radio without an interface on the frame's channel
  (`-EINVAL`), which wmediumd logs (`nl: cmd 2, …: Invalid argument`).
- **A band that is down:** the link plan has no radio for it, so no link update ever set its pairs. They stayed at
  30 dB for the whole run, and every group-addressed frame of its band was copied to its radio and refused. In
  `sim-links` (node 7 flies), that's about 21 a second once `mesh5` runs on the two ground nodes.
- **Other channels:** the link updates skipped them (`Outcome::OtherChannel`), so they stayed at 30 dB. A power-off
  didn't cut them either, though ADR-108 item 1 cuts every link of a node that is off. Now the file cuts them for the
  whole run.
- **Measured** in `sim-links`, locally (2026-12-24): the refused copies in wmediumd's journal, and its lines in the
  test's output.

  | `sim-links` | Before | After |
  |---|---|---|
  | Refused in the whole run (journal) | 2,414 | 310 |
  | Refused since `mesh5` runs (about 90 s) | 1,886 | 0 |
  | Refused lines / output lines | 2,418 / 4,413 | 310 / 2,770 |

  After the change, all 310 fall within the 5 s of the containers' boot (16.0 to 21.1 s of the VM's uptime). Before,
  they ran from the boot to the end of the run, which ended at the failed subtest.
- **The log can undercount:** after wmediumd's first netlink overrun, libnl's strict sequence check drops the error
  replies, so `nl_err_cb` logs no more refusals. Counts from the log are a floor for runs with heavy traffic. #381's
  patch 0007 turns auto-ACK off.
- **Not in the file:** a budget that is no finite number. Positions change, and a run can take a budget from finite
  to infinite and back (an exponent near the largest `f64` gives an infinite loss past 1 m). The file is read once.
- **Data, not code** (ADR-081, ADR-125): the same `ifaces.links`, at ADR-107's cut. libconfig's scanner skips the
  comments, and the pinned fork loads the file (`sim-links`).

## Rejected alternatives
- **Those pairs over the wserver socket at setup:** as in ADR-125, more requests per setup, and code in the link
  updates for pairs the link plan doesn't hold.
- **Leaving down bands' radios out of the stations:** wmediumd would then never copy a frame to them. But the
  stations would no longer be every radio of the run (ADR-096 item 2, checked by `sim-testbed`). And it doesn't help
  other channels: one mechanism handles all three.
- **Following radar moves:** the file is read once. The testbed would have to watch each node's channel over nl80211
  and set pairs as nodes move, for a transient that lasts seconds.
- **No reasons in the file:** a run's `wmediumd.cfg` would no longer say why a pair is cut. The comments cost about
  15 bytes a link.

## Consequences
- **Code:**
  - `testbed::wmediumd`: `Cut`, each station's band as the link plan runs it, `WmediumdConfig::cut_links` with its
    reason, the links' comments;
  - `testbed::air`: `LinkUpdates` sets a budget that is no finite number to the cut's SNR.
- **Tests:**
  - **Unit:**
    - the exact file of a `uas` node and a second mesh name, with each reason;
    - the reasons' text forms;
    - a property test over 1–10 nodes on the ground, `uas` or with `mesh24` down, in meshes "a" to "c", standing or
      walking: a pair is cut, once and for its reason, if and only if it crosses bands, has a band that is down, or
      the link plan puts its radios on different channels; and the link updates set both directions of every other
      pair first, then never a cut one, through the walks and a power cycle;
    - a budget that is no finite number is cut: from t = 0, and once a walking node leaves a finite one;
    - no link update sets a pair the configuration cuts, through link events and a power cycle.
  - **VM `sim-links`:** once `mesh5` runs, hwsim refuses no copy. It failed before the change (1,886 in 90 s) and
    passes after it.
- **Size:** at most N(2N − 1) links for N nodes. With every node in one mesh on the ground, still N² (2,500 at 50
  nodes, about 85 kB with the comments).
- **Docs:** 08 §2.1, §2.3, §4; ADR-105 and ADR-125 marked.
- **Follow-ups:** #388 (the deaf radio), #389 (acknowledgements of refused frames).
