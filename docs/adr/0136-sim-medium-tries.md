# ADR-136 The simulator's medium: each try decided when it starts, a retry's backoff its sender's own **[Amended by ADR-139: item 4, hwsim takes frames through mac80211's scheduler; item 5, `probe-delay` takes the whole probe again; ADR-159: item 1, a queue per destination; ADR-163: item 1, a backoff after each frame]**

- **Status:** Accepted
- **Date:** 2026-12-25
- **Amends / supersedes:** amends ADR-087 (an eighth patch to the wmediumd fork) and ADR-112 item 2 (a frame's record
  is sent once its tries ended); 08 §2.2, §2.3, §2.6, §4
- **Issue / PR:** #408 (step 1 of the fix); the experiment's run c probe from another sender (#411's second commit,
  which landed after its merge)

## Decision
Owner decisions after the experiment `medium-backlog` (#411).
1. **The medium is a sequence of tries** (Skein's patch 0008, `medium.c`). Each medium, a band's stations (ADR-096),
   carries one try at a time.
   - **A station's access category sends its frames in order,** a try at a time. A frame's first try is ready when
     the frame before it ended, or when it was queued. Each retry at the same rate is ready after its backoff: half
     the contention window, doubling up to the queue's `cw_max`, as the fork charged it. A retry at the next rate of
     the table has none, as before.
   - **A try takes the medium** for its DIFS and TXTIME, and a failed one for its ACK timeout too.
   - **A retry's backoff is its station's own:** the medium carries other stations' tries meanwhile.
   - **Contention:** of the tries waiting for the medium, the one ready first goes first, then the higher access
     category, then the frame queued first. Deterministic, like the fork's model.
   - **Each try is decided when it starts,** from the link then: a frame queued while a link is cut gets through once
     the link is back, and so does a retry. With a fixed error probability (`ERRPROB` mode), one draw per frame, as
     before.
   - **Unchanged:** a frame alone on the medium takes, and is charged, the time it was before: every try's DIFS,
     TXTIME and failed ACK timeout, and the retries' backoffs. A frame to a group, or without an ACK, goes out once.
     The rate model and the error model are the fork's with patches 0002–0005.
2. **A frame's record is sent once its last try ended,** with its first try's start, so it holds only what was on the
   air. Its fields are unchanged (ADR-112 item 2).
3. **`medium.c` never reads the clock:** wmediumd passes the time, its link and its random draws, so a C check drives
   it with hand-made frames and a clock of its own (`medium-check`).
4. **Not yet: hwsim's queue management** (#408, step 2, its own ADR). hwsim drains mac80211's queues into wmediumd at
   once:
   - a sender's frames to a live station still wait behind those to a dead one;
   - frames hwsim frees after 200 waiting for their tx status still take the air;
   - datagrams queued during a cut arrive once the link is back, instead of being dropped by mac80211's FQ-CoDel.
5. **Two VM tests follow the medium:**
   - **`sim-traffic` asserts the drain:** its probe's datagrams sent from the restore on arrive within 0.5 s
     (`restore-drains`; 31 and 35 ms in its runs, at most 44 ms in the experiment, 13 s before). It logs each radio's
     `d_tx_dropped`.
   - **`sim-traffic`'s `probe-delay` takes the load before the cut,** 40–75 s, as `probe-delivered`, its count bound
     80 % of the datagrams sent, as before (1400 of 1750). Its bounds were set for the download's load; the datagrams
     queued during the cut now arrive 1–5 s late (item 4), which put its `p(95)` at 1.92 s. The cut stays judged by
     `cut-heals` and `no-gap`, the restore by `restore-drains`; step 2 judges the datagrams sent during the cut.
   - **`wmediumd`'s shared medium** (#211): a busy `mesh5` lengthened `mesh24`'s round trip 64 times when a frame
     waited for every frame queued on its medium; now it waits for the try on the air, 5.0–5.8 times in four runs
     (0.65–0.88 times with one medium per band, three runs). Its bound, 10 times, is 3 times.

## Why
- **The experiment** (#411; 75–85 s cut under a probe of 50 datagrams a second):

  | | Before | Patch 0008 |
  |---|---|---|
  | a, b: datagrams sent after the restore | up to 13–14.6 s late | at most 42 ms late |
  | c: another node's probe on an untouched link | up to 16.3 s late | at most 44 ms late |
  | c: the sender's own probe on an untouched link | up to 16.3 s late | up to 4.6 s late (step 2) |
  | a, b, c: datagrams sent during the cut | lost | 189–209 arrive at the restore, a few seconds late (step 2) |

- **Each try at its time:** the fork decided a frame's every try when hwsim handed it over, so a frame queued during a
  cut and sent after the restore still failed, and its whole retry chain kept the medium.
- **Backoff is idle air:** in CSMA/CA, a station's backoff slots are free for the others. The fork charged them to
  every station of the medium, and at a contention window of 1023 a retry's backoff, 4.6 ms on average, dwarfs its
  PPDU, ~0.1 ms. A dead link stalled its whole channel; the medium was busy ~4% of the time.
- **The same charge alone:** the fork's model is what the rate model and the VM tests' bounds were set against; the
  change is in when tries happen, not in what they cost.
- **One patch:** in a medium of tries, a retry's backoff is its sender's own by construction; a patch that kept the old
  charge first would only be undone.

## Rejected alternatives
- **Each frame's tries decided together when its first try starts:** a frame that straddles a restore would still fail
  all its tries, and its retries would stay back to back.
- **A random draw for contention:** closer to DCF, but runs would vary more than the fork's deterministic model.
- **VM tests only:** the scheduler is the core of the medium; a check of its rules on hand-made frames pins each one.

## Consequences
- **Code:** wmediumd patch 0008: `medium.c` and `medium.h`; `queue_frame`, the timer and the frame record in
  `wmediumd.c`; the record's comment in `frames.h`. `check/medium-check.c` in the package's check phase.
- **Tests:**
  - `medium-check`: 48 checks of the rules above;
  - the VM tests, `wmediumd` and the `sim-*` ones, with item 5's changes;
  - the experiment, run again (*Why*).
- **Docs:** 08 §2.2 (the medium's limits), §2.3 (the medium, the frame records), §2.6, §4 (`sim-traffic`); ADR-087
  and ADR-112 are marked.
