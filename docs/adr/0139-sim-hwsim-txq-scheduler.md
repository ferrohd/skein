# ADR-139 The simulator's hwsim takes frames through mac80211's TXQ scheduler, with AQL and airtime fairness **[Amended by ADR-159: item 5, #455 done; ADR-164: item 1, a management TXQ's frame refunded where AQL charged it; item 5, #457 done; ADR-170: item 1, frames taken under the RCU read lock]**

- **Status:** Accepted
- **Date:** 2026-12-25
- **Amends / supersedes:** amends ADR-088 (a second patch to `mac80211_hwsim`) and ADR-136 items 4 and 5; 07 §5.2;
  08 §2.1, §2.2, §2.3, §4
- **Issue / PR:** #408 (step 2 of the fix); follow-ups #455, #456, #457

## Decision
Owner decisions while planning and measuring step 2 of #408.
1. **A second patch to `mac80211_hwsim`** (`nix/pkgs/mac80211-hwsim/patches/0002`; GPL-2.0-only, kernel code,
   `risk:high`; `checkpatch.pl --strict` clean; for the simulator only, as ADR-088 item 1).
   - **hwsim takes frames as a driver with a hardware queue does,** as mt76 does (`mt76/tx.c`). `wake_tx_queue`
     schedules the TXQ. hwsim then takes a frame a TXQ, in the order of `ieee80211_next_txq()`, while fewer than
     `tx_depth` frames of the access category wait for their tx status from wmediumd. A tx status makes room and takes
     the next.
   - **A frame is queued as it is sent,** under the lock its tx status takes to find it. hwsim queued it after
     sending it, so a tx status that came first, when the sending vCPU was descheduled, found nothing; the frame then
     waited for good. Harmless before, it now holds its room: in a run of the experiment, four such tx statuses
     stopped node 1's `mesh24` at depth 4 (*Why*).
   - **When wmediumd releases its socket,** hwsim frees the frames still waiting for its tx status, which would hold
     their room for good, and takes frames again on its own medium. wmediumd sends no tx status for a frame from a
     sender it does not know ("Unable to find sender station"); such a radio would stop once `tx_depth` frames wait,
     and every radio skein-sim creates is a station of the configuration it writes (08 §2.3).
   - **AQL and airtime fairness are on** (`NL80211_EXT_FEATURE_AQL`, `NL80211_EXT_FEATURE_AIRTIME_FAIRNESS`), at
     mac80211's own limits (`IEEE80211_DEFAULT_AQL_TXQ_LIMIT_L` and `_H`, `IEEE80211_AQL_THRESHOLD`).
   - **Each unicast data frame's airtime is reported** to mac80211 (`ieee80211_sta_register_airtime`), from the rates
     of its tx status, by mac80211's own `ieee80211_calc_tx_airtime`, as mt76 reports its hardware's. A station whose
     frames take long, such as a dead one's with their retries, gets fewer turns.
   - **On hwsim's own medium** a frame completes as it is sent, so the queues drain as before.
2. **`tx_depth`, a module parameter, defaults to 4:** the smallest of 2, 4 and 8 that keeps the VM tests' rates
   within `main`'s spread, three runs each (*Why*). Depth 2 costs a sixth of `sim-traffic`'s download. simhost sets
   nothing.
3. **`sim-traffic`** (undoing ADR-136 item 5's interim window):
   - its `probe-delay` takes the whole probe again, with its count bound at 2000 again: the datagrams queued during
     the cut are dropped in mac80211's queues, not sent late;
   - the frames hwsim frees while they wait for their tx status are asserted to be none (logged since #451), and so
     are the tx status reports it refuses (wmediumd's journal), from t = 0 to the flows' end: a refused one now
     means a frame that holds its room for good. A planted revert fails it only when the race hits.
4. **Not offered to Linux for now,** as ADR-088 item 4 (#207).
5. **What the depth only bounds, and what step 2 exposed,** are follow-ups:
   - **#455:** wmediumd keeps one queue per sender and access category (ADR-136 item 1), so a sender's frames to a
     live station wait behind the up to `tx_depth` it holds for a dead one. MT7916's hardware queues per station
     (`MT_PLE_AC_QEMPTY(ac, wcid)`, `mt7915/debugfs.c`), so a dead neighbour never delays a live one's frames there.
   - **#456:** a frame counts as ready from when it was queued (ADR-136 item 1), so a sender's backlog always goes
     before a frame another station queued later, where DCF's backoff before each next frame would let it in.
   - **#457:** hwsim reports a failed frame of a Block Ack session without `IEEE80211_TX_STAT_AMPDU_NO_BACK`, so
     mac80211 sends no BAR. Now that the cut's frames fail instead of arriving late, the receiver's reorder buffer
     holds the first frames after a restore until its timeout, `HT_RX_REORDER_BUF_TIMEOUT` (`HZ / 10`).

## Why
- **The experiment** (`medium-backlog`, #411; 75–85 s cut under a probe of 50 datagrams a second), at depth 4,
  this change as merged:

  | | Patch 0008 alone (ADR-136) | With patch 0002 |
  |---|---|---|
  | c: the sender's own probe on an untouched link | up to 4.6 s late | up to 201 ms late, 9 of 500 lost |
  | c: another node's probe on an untouched link | up to 44 ms late | up to 2 ms late |
  | a, b: datagrams sent during the cut | 189–209 arrive at the restore, seconds late | 1 and 0 of 500 arrive: dropped in mac80211's queues |
  | a, b: datagrams sent after the restore | at most 42 ms late | at most 111–112 ms late: the receiver's reorder buffer (#457) |
  | frames hwsim freed waiting for their tx status | 202, 202, 707 | none; no tx status refused |

  In run c the cut probe takes node 4 from 80 s, as before; 278 of its 500 datagrams sent during the cut arrive.

- **The depth** (VM tests, three runs each, 2026-12-25; the experiment's run c, one run each):

  | | `sim-traffic` download (Mb/s) | `wmediumd`: `mesh24` beside a busy `mesh5` | `mesh5` iperf (Mb/s) | c: same sender, worst |
  |---|---|---|---|---|
  | patch 0008 alone | 47.3, 49.2, 49.6 | 0.61–0.71 → 60–122 ms | 5.01 | 4.6 s |
  | depth 2 | 40.2, 40.9, 41.9 | 0.57–0.64 → 8.1–8.3 ms | 5.03 | 98 ms |
  | depth 4 | 48.9, 48.2, 45.7 | 0.63–0.71 → 16.8–17.0 ms | 5.03 | 210 ms, 9 of 500 lost |
  | depth 8 | 49.3, 49.0, 47.0 | 0.70–0.89 → 21.6–21.8 ms | 5.03 | 444 ms, 58 of 500 lost |

  - **Throughput:** a frame waits for wmediumd's round trip in the VM before the next is taken; at depth 2 that
    costs the download a sixth. From depth 4 the rates are within `main`'s spread.
  - **Blocking:** a sender's frames to a live station wait behind the up to `tx_depth` it holds for a dead one, each
    ~33 ms of retries (#455); a frame beside a busy band waits behind the up to `tx_depth` frames another station
    queued before it, ~2 ms each at 6 Mb/s (#456). Depth 4 halves depth 8's same-sender blocking.
  - **ADR-136's 5.0–5.8×** for a shared medium came from earlier runs; patch 0008 alone gives 60–122 ms today, so
    the `wmediumd` test's comment quotes these runs.
- **The race** (item 1): in runs with the host loaded, wmediumd logged 2–6 tx status reports hwsim refused, none
  with the lock. In one, node 1's `mesh24` stopped at 71.6 s, after the fourth; the runs with two or three had a
  lower download (45.7 and 47.0 Mb/s).
- **As drivers do:** ath9k, ath10k and mt76 take frames through `ieee80211_next_txq()` while their hardware has room,
  so mac80211's FQ-CoDel (2016), airtime fairness (Høiland-Jørgensen et al., "Ending the Anomaly", USENIX ATC 2017)
  and AQL (Linux 5.5) act. hwsim drained every TXQ at once, so in the simulator none of them did, and hwsim freed 100
  frames whenever 200 waited, which wmediumd still put on the air.
- **Airtime reported:** without it, the scheduler gives every station a turn in order, and a dead station's frames,
  ~33 ms each with their retries, as many turns as a live one's, ~0.1 ms.

## Rejected alternatives
- **AQL alone, no depth of hwsim's own:** AQL lets a station hold 5–12 ms of estimated airtime, tens of small frames,
  all in wmediumd's one queue per sender, behind a dead peer's.
- **Round-robin without airtime:** see *Why*.
- **A fixed depth:** a module parameter lets an experiment vary it without a rebuild.
- **The BAR fix (#457) in this change:** it changes patch 0001 (ADR-088 item 2) and adds a BAR per failed frame
  during a cut; its own measurement.

## Consequences
- **Code:** `mac80211_hwsim` patch 0002: the pull (`hwsim_tx_pull`, `hwsim_tx_schedule`), the frames pending per
  access category, the airtime report, the features, the frames freed when wmediumd goes (`hwsim_flush_pending`,
  `hwsim_tx_kick_work`), the module parameter `tx_depth`.
- **Tests:**
  - `sim-traffic`: item 3;
  - `wmediumd`: it stops wmediumd while `mesh5` is busy, and `mesh5` then carries a ping on hwsim's own medium;
  - the other VM tests that load Skein's hwsim (`simhost`, the `sim-*` ones, `mesh-3`), unchanged;
  - the experiment, run at each depth (*Why*);
  - planted bugs in the patch.
- **Docs:** 07 §5.2 (the package); 08 §2.1, §2.2 (contention), §2.3 (hwsim's queues), §4 (`sim-traffic`,
  `wmediumd`); the `wmediumd` test's comment on its shared-medium bound; ADR-088 and ADR-136 are marked.
