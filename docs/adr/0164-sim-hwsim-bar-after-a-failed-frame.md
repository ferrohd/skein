# ADR-164 The simulator's hwsim: a BAR after a failed frame that reaches the receiver, and AQL refunded where it charged

- **Status:** Accepted
- **Date:** 2026-12-27
- **Amends / supersedes:** amends ADR-088 item 2 (patch 0001) and item 1 (a third patch), ADR-139 item 1 (patch 0002)
  and item 5 (#457 done); 07 §5.2; 08 §2.2, §2.3, §4
- **Issue / PR:** #457; follow-ups #610, #611

## Decision
Owner decisions while planning and measuring #457.
1. **A failed frame of a Block Ack session is reported without a Block Ack** (patch 0001 amended, not a new patch):
   `IEEE80211_TX_STAT_AMPDU_NO_BACK` with the one-frame A-MPDU status of ADR-088 item 2, as iwlwifi reports a single
   frame that fails in an aggregation queue. mac80211 then sends a BAR whose start sequence number (SSN) is the failed
   frame's + 1, and if the BAR fails, sends it again after the next acknowledged frame.
2. **hwsim takes frames from userspace from 16 bytes** (a new patch 0003), not from a three-address header's 24: a BAR
   is 20 bytes, a PS-Poll 16. 16 bytes hold the frame control, duration and the two addresses hwsim's receive path
   reads (`offsetof(struct ieee80211_hdr, addr3)`). mac80211 checks each frame's length for its type; its own minimum
   is 16, and the only control frames it takes are PS-Polls and BARs (`should_drop_frame()`). A separate bug, so a
   separate patch.
3. **A frame of a station's management TXQ gets that TXQ's access category as its queue mapping** (patch 0002
   amended), so AQL refunds the access category it charged, and hwsim counts the frame in the `tx_depth` slots of the
   access category it was taken for. In this PR, as #457 cannot work without it.
4. **No CI guard on the BAR's effect:** the experiment `medium-backlog` records it, as for #408; no test bound changes.
   The experiment gains run d, b's link degraded by 22 dB from 75 s to 85 s (*Why*), and records the BARs, the frames
   given up and each radio's AQL pending airtime.
5. **The BARs' airtime is accepted,** and recorded in 08 §2.2: a BAR per frame given up, with its own 11 tries when the
   peer is gone.
6. **Follow-ups:**
   - **#610:** mac80211's reorder buffer releases only the frames before a BAR's SSN; the frame at the SSN waits for the
     next frame on its TID. mt76 releases from the SSN too.
   - **#611:** the AQL mismatch is mac80211's (`ieee80211_tx_dequeue` charges `txq->ac`, the tx status refunds the
     skb's queue mapping); an upstream fix is tracked there, deferred as #207.
   - None of the three patches is offered to Linux for now (ADR-088 item 4, #207).

## Why
- **The flag alone changed nothing** (the experiment, 2026-12-26): the BARs were sent, but the first datagrams after a
  restore were still held 101–107 ms, and on the lossy link 23 of 27 that got through waited about 106 ms. Two bugs
  stood between the BAR and the receiver:
  - **hwsim refused every BAR wmediumd delivered:** `hwsim_cloned_frame_received_nl()` drops a frame shorter than 24
    bytes, while wmediumd decides the ACK from the link (08 §2.3), so the sender saw the BAR acknowledged. In run d,
    wmediumd's refusals (`nl: cmd 2 … Invalid argument`) equalled the acknowledged BARs in every second from 75 s to
    84 s.
  - **The BARs stopped 6–8 s into a cut:** a BAR keeps its TID's queue mapping, BE, but goes through the station's
    management TXQ, VO. AQL charged its estimated airtime to VO at dequeue and refunded BE at the tx status, so VO's
    pending airtime only grew, until `ieee80211_txq_schedule_airtime_check()` closed VO at 12 000 µs
    (`IEEE80211_DEFAULT_AQL_TXQ_LIMIT_H`) for the radio's lifetime, and with it every management frame on a station's
    TXQ: BARs, ADDBA, mesh peering. With the flag alone, `vm-sim-links` failed: a node that came back finished SAE
    but never mesh peering, held in HOLDING and OPN_SNT for 115 s at full signal.
  - **The leak was already on `main`,** at a smaller scale: each ADDBA request leaves its estimate, 64–216 µs per radio
    in the experiment, and every run logs mac80211's "pending airtime underflow" warning for BE. No in-tree driver
    combines AQL (ath10k, mt76) with management TXQs (iwlwifi, hwsim); patch 0002 does (ADR-139 item 1).
- **The experiment** (`medium-backlog`, 2026-12-27), `main` with the experiment's change against this change, two runs:

  | | `main` | This change |
  |---|---|---|
  | a, b: datagrams sent in the restore's second (85–86 s), the longest delay | 108–109 ms | 19–20 ms |
  | d: datagrams sent during the degrade that got through | 17, 16 later than 90 ms, median 107 ms | 24 and 24, 0 and 1 later than 90 ms, median 2 ms |
  | c: the sender's own probe on an untouched link, the longest delay | 40 ms | 35–36 ms |
  | c: another node's probe on an untouched link, the longest delay | 2 ms | 2 ms |
  | each radio's VO pending airtime at the end | 64–216 µs | 0 |
  | BARs on a healthy link | none | none |

  - **What remains after a restore** is one probe interval, 20 ms: the BAR moves the window to the first new frame,
    which then waits for the next frame on its TID (#610). On the lossy link the next BAR releases it.
  - **The one datagram held on the lossy link** was the first to get through, at 77.9 s, after nearly 3 s with none,
    while rate control settled: a BAR that fails is sent again only after the next acknowledged frame, 260 ms later.
- **The BARs' airtime** (*Decision* item 5), node 1's on `mesh24` during the 10-s cut or degrade: 391 and 423 BARs in
  runs a and b, 267 and 288 ms, 2.7–2.9 % of the band's airtime (at most 3.7 % in a second); 391 in run d, 35 ms,
  0.35 %.
- **As drivers do:** iwlwifi sets `IEEE80211_TX_STAT_AMPDU_NO_BACK` for a single frame that fails in an aggregation
  queue (`iwl_mvm_rx_tx_cmd_single`). MT7916's BARs are its firmware's; mt76 never sets the flag. hwsim's own medium
  delivers every frame mac80211 sends, whatever its length, so only the wmediumd path lost short frames.

## Rejected alternatives
- **wmediumd pads a short frame to 24 bytes:** the receiver would see a frame longer than the one sent, and the hwsim
  bug would stay hidden in the medium.
- **Patch 0003's fix in patch 0001:** one patch for two bugs, which Linux would take apart.
- **mac80211 built by Skein with a BAR that releases from its SSN:** a new package and ADR, `risk:high`, for 20 ms after
  a restore; #610 weighs it against offering the fix to Linux.
- **No management TXQs while AQL is on,** as mt76: closest to MT7916, but management frames would bypass the pull and
  count in their queue mapping's slots.
- **AQL off:** nothing charged, but parity with mt76, which turns AQL on, would be lost.
- **A VM test asserting the delay after a restore:** owner decision, the experiment records it.

## Consequences
- **Code:** `mac80211_hwsim` patch 0001 (`hwsim_tx_status_ampdu`), patch 0002 (`hwsim_tx_pull`), new patch 0003
  (`hwsim_cloned_frame_received_nl`); each `checkpatch.pl --strict` clean.
- **Tests:**
  - the experiment `medium-backlog`: run d, its summaries;
  - the VM tests that load Skein's hwsim (`wmediumd`, `simhost`, the `sim-*` ones, `mesh-3`), unchanged. `vm-sim-links`
    guards item 3: without it, a node that comes back never finishes mesh peering, and the test fails;
  - planted bugs in the patches: without item 3, VO closes and the first datagrams after a restore wait 104–109 ms;
    without item 2, they wait 105–109 ms, and on the lossy link 21 of 22 wait over 90 ms; with the flag on acknowledged
    frames too, a healthy link carries a BAR per frame, about 50 a second.
- **Docs:** 07 §5.2 (the package); 08 §2.2 (Block Ack), §2.3 (hwsim's queues, refused frames), §4 (`medium-backlog`);
  ADR-088 and ADR-139 are marked.
