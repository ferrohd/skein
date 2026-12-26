# ADR-159 The simulator's medium: a queue per destination

- **Status:** Accepted
- **Date:** 2026-12-26
- **Amends / supersedes:** amends ADR-136 item 1 (a ninth patch to the wmediumd fork, ADR-087) and ADR-139 item 5
  (#455 is done); 08 §2.2, §2.3
- **Issue / PR:** #455 (step 3 of #408)

## Decision
Owner decisions while planning #455.
1. **A queue per destination** (Skein's wmediumd patch 0009, `medium.c`). Each access category of a station keeps a
   queue for each receiver address (the next hop, an address of no configuration too) and one for every group
   address. A queue sends its frames in order, a try at a time, retries included. It exists while it holds a frame.
2. **The head of each queue contends on its own,** under ADR-136's rules: of the tries waiting, the one ready first
   goes first, then the higher access category, then the frame queued first. A retry's backoff is its frame's own, so
   the station's frames to other destinations go meanwhile. What a frame is charged is unchanged.
3. **hwsim's `tx_depth` stays 4** (ADR-139 item 2). What remains of the same-sender delay, up to 44 ms in the cut's
   first seconds, is the wait for one of its slots, which frames to the dead neighbour hold: #560 bounds hwsim's
   waiting frames per station instead, as AQL bounds MT7916's.
4. **CI pins the rules in `medium-check`** (13 new checks; the harness's receiver addresses are unicast ones, as
   hwsim's, and a frame is a group frame by its address, as wmediumd decides it). The experiment judges the effect.
   No new VM test.
5. **#456** (a sender's next frame contends after a backoff of its own) comes separately.

## Why
- **The experiment** (`medium-backlog`, #411; 75–85 s cut under a probe of 50 datagrams a second; hwsim's depth 4):

  | | ADR-139 (patch 0008, hwsim patch 0002) | With patch 0009 |
  |---|---|---|
  | c: the sender's own probe on an untouched link, during the cut | up to 201 ms late, 9 of 500 lost | up to 44 ms late, none lost |
  | c: another node's probe on an untouched link | up to 2 ms late | up to 2 ms late |
  | a, b: datagrams sent after the restore | up to 111–112 ms late (#457) | up to 105–113 ms late |
  | frames hwsim freed; tx status reports it refused | none; none | none; none |

  The 34–44 ms are in the cut's first 3 s, 1–2 ms after. In run c the cut probe takes node 4 from 80 s, as before;
  298 of its 500 datagrams sent during the cut arrive.

- **The state of the art queues per destination:**
  - **MT7916:** its hardware keeps a queue per station and access category (`MT_PLE_AC_QEMPTY(ac, wcid)`,
    `mt7915/debugfs.c`), and the driver puts each station in a group of the firmware's deficit round-robin scheduler
    (`mt7915_mcu_add_group`, `MCU_EXT_CMD(SET_DRR_CTRL)`). A dead neighbour's frames don't wait in front of a live
    one's.
  - **mac80211** keeps a queue per station and TID; **ath9k** per-TID software queues, and it puts a failed frame back
    in its TID's queue (`tid->retry_q`), so other stations go before its retry.
  - **ns-3** keys its queues by receiver and TID, with one for broadcast frames per transmitter
    (`WifiMacQueueContainer`), and a scheduler chooses the next queue of an access category.
  - **802.11's EDCA** has one backoff per access category and leaves which frame goes next to the implementation.
- **Each head contends:** the closest to per-station queues served in turn, and the smallest change to ADR-136's
  rules, deterministic as they are.
- **By receiver address:** MT7916 queues per station and access category, not per TID.

## Rejected alternatives
- **One backoff per station and category,** 802.11's EDCA literally, with a round-robin among destinations: a live
  frame's success would reset the contention window and shorten a dead frame's chain, which changes what a dead link
  costs; it overlaps #456.
- **The oldest head first,** ns-3's default: a dead frame stays the oldest and keeps the medium for its whole chain.
- **Per receiver and TID,** as mac80211 and ns-3: two TIDs share each access category, which wmediumd would order only
  by readiness; MT7916 doesn't split them.
- **A VM test of run c's shape with a bound on the delay:** no bound is in the plan, and `medium-check` pins the rules
  deterministically.

## Consequences
- **Code:** wmediumd patch 0009: `medium.c`, `medium.h`, and `struct dqueue` in `wmediumd.h`.
- **Tests:** `medium-check`, 61 checks; planted bugs; the VM tests that use wmediumd; the experiment, run again.
- **Docs:** 08 §2.2 (the medium's limits), §2.3 (the medium); ADR-136 and ADR-139 are marked.
