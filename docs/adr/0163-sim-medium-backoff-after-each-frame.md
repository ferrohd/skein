# ADR-163 The simulator's medium: a backoff after each frame, so a station's backlog doesn't always win the medium

- **Status:** Accepted
- **Date:** 2026-12-26
- **Amends / supersedes:** amends ADR-136 item 1 (a tenth patch to the wmediumd fork, ADR-087); 08 §2.2, §2.3
- **Issue / PR:** #456

## Decision
Owner decisions while planning and measuring #456.
1. **A backoff after each frame** (Skein's wmediumd patch 0010, `medium.c`). Once a frame's last try ended,
   acknowledged or dropped, its station's access category backs off before the first try of its next frame, to any
   destination. The backoff is half its smallest contention window, as wmediumd charges a first retry's: 67 µs for BE
   and BK, 31 µs for VI, 13 µs for VO (the fork's windows, mac80211's defaults). A frame another station queued
   meanwhile goes first, and a frame queued once the backoff is over goes at once.
2. **Unchanged:**
   - a retry's backoff is its frame's own, and between a frame's tries the category doesn't back off (ADR-159);
   - the backoff is idle air, charged to no frame and not busy time;
   - a frame that never took the air leaves none;
   - contention stays deterministic (ADR-136).
3. **The `wmediumd` test's bound for a shared medium stays 3 times:** a busy `mesh5` now lengthens `mesh24`'s round
   trip 6.3–7.5 times (*Why*). The test's comment quotes these runs.
4. **The download's cost is accepted** (*Why*), and recorded in 08 §2.2.
5. **Per-category AIFS and VI's and VO's TXOP bursts** are a follow-up, #569.

## Why
- **802.11:** "A backoff procedure shall be performed immediately after the end of every transmission … even if no
  additional transmissions are currently queued … This assures that transmitted frames from a STA are always separated
  by at least one backoff interval" (802.11-1997 §9.2.5.2; EDCA keeps it per access category). wmediumd backed off
  only before retries, and a frame counted as ready from when it was queued, so a station's backlog went first.
- **The runs** (three each, 2026-12-26, against `main` with patch 0009):

  | | `main` | With patch 0010 |
  |---|---|---|
  | `wmediumd`: `mesh24` beside a busy `mesh5`, one medium | 0.56–0.79 → 16.9–17.0 ms | 0.60–0.70 → 4.19–4.53 ms |
  | `wmediumd`: the same, one medium per band | 0.58–0.76 → 0.50–0.51 ms | 0.63–0.73 → 0.51–0.57 ms |
  | `wmediumd`: the busy `mesh5`'s iperf | 4.92–5.03 Mb/s | 4.61–4.92 Mb/s |
  | `sim-traffic`: download, median | 47.7, 48.7, 47.9 Mb/s | 44.0, 44.6, 44.7 Mb/s |
  | experiment `medium-backlog`, run c: the sender's own probe during the cut | up to 44 ms (ADR-159) | up to 50 ms, none lost |

  The VM tests that use wmediumd pass, and so do the experiment's other probes (2 ms; 102–106 ms after the
  restore, #457).
- **The download's cost:** the download runs on `mesh24` (HT40), which `main` keeps 85–93 % busy with tries: node 4's
  1586-B data frames, 161 µs a try, and node 1's TCP acknowledgements. At 67 µs a frame the backoffs could take 37–41 %
  of the time. Idle time grew only from 15 % to 23 % (61–70 s, the download alone): about four in five backoffs
  elapse while the other node's frame is on the air. The rest cost the download 7.7 %.
  - **Not more than DCF:** DCF counts backoff slots only while the medium is idle, so a station's backoff cannot
    elapse during another's frame. On a busy medium the model idles less than DCF, not more.
  - **Against hardware:** hardware pays a backoff, DIFS and preamble once per A-MPDU. hwsim sends each MPDU on its own
    (08 §2.2), so the model pays them per MPDU, as it paid DIFS and preamble before.
- **The mean, deterministic:** ADR-136 kept contention deterministic. With DCF's draws, a frame another station
  queued has about even odds against the backlog's next frame; with the mean it goes first. That's slightly
  optimistic, and bounded by the frame on the air.
- **The whole access category:** one contention function per category, as EDCA. A station sending to several
  neighbours gets one share of turns, not one per neighbour.
- **Only at a frame's end:** ADR-159's interleave stays, so the station's frames to other destinations go during a
  retry's backoff.

## Rejected alternatives
- **A backoff on arrival too,** for a frame that finds the medium busy, with ties to the frame queued first: the
  standard's other rule, but a newcomer could then wait one more backlog frame (slightly pessimistic), and it's one
  more rule.
- **Random draws** from wmediumd's `drand48` stream: DCF's distribution, but runs vary more (ADR-136), and same-slot
  ties would need collisions to be faithful.
- **Per destination:** a station with several neighbours would get a share of turns for each.
- **After every try:** it would trim ADR-159's interleave by a backoff per failed try.
- **The backoff counted only in idle time** (DCF's freeze): more faithful on a busy medium, but it adds state per
  category and lowers throughput further; not needed for #456.

## Consequences
- **Code:** wmediumd patch 0010: `post_backoff` and `struct wqueue`'s `after`.
- **Tests:**
  - `medium-check`, 68 checks: 7 new, and 3 that expected a station's next frame at its previous frame's end now
    expect it a backoff later;
  - planted bugs;
  - the VM tests that use wmediumd;
  - the runs above.
- **Docs:** 08 §2.2 (contention), §2.3 (the medium's order); the `wmediumd` test's comment; ADR-136 is marked.
