# ADR-204 A gray link: wmediumd loses its unicast data frames, never acknowledged, while its broadcasts pass **[Amended by ADR-213: item 6, the scenario's times and its `mesh24` variant]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-092 (item 3: the link states gain gray) and ADR-107 (item 5: what a gray link
  does, its precedence and its `--links` form), both from S2.14f; ADR-087 (Skein's wmediumd patches gain 0011); 08
  §2.3, §2.5; 12 §5 (S2.14c split into S2.14c, S2.14f and S2.14g)
- **Issue / PR:** #685 (S2.14c); follow-ups #809 (S2.14f, the event), #810 (S2.14g, the scenario)

## Decision
Owner decisions on #685, 2026-12-31.
1. **The drop lives in wmediumd, never acknowledged** (Skein's patch 0011). A link direction is gray or not, set by a
   one-way wserver update, `ONE_WAY_GRAY_UPDATE` (request 27, reply 28: both addresses and a byte, 1 gray, 0 not; the
   SNR updates' replies), in any of wmediumd's modes. On a gray direction every try of a unicast data frame is lost:
   its sender gets no ACK, retries along its rate table, pays each try's airtime and ACK timeout, and gives up, so its
   failure count (`tx_failed`), its rate control and mac80211's loss event see it. The frame is never delivered.
2. **What passes:** group-addressed frames (beacons, OGMs, ELP broadcasts, broadcast data), decided per receiver at
   delivery as before, and unicast management (peering, SAE, block-ack setup, HWMP) and control frames, which keep the
   link's error probability. Data frames are every data subtype: QoS data, null data, and frames sent without an ACK.
3. **Every try is lost:** Lundgren's gray zone, where "data messages cannot be exchanged"; no loss value to derive,
   no parameter.
4. **Both directions in the event** (S2.14f), as every link event acts; the wire message is one-way, as the SNR's.
5. **The event** (S2.14f, amending ADR-092 item 3 and ADR-107 item 5): `link_gray { at_s, nodes = [a, b], band? }`,
   both bands of two `ground` nodes without `band`, ended by `link_restore`.
   - **Link states:** normal → gray; gray → normal by a restore; gray → cut (a gray link that then dies), and cut →
     normal by a restore. Refused: gray on a gray, cut or degraded link, and degrading a gray link.
   - **What it does:** a gray link keeps its budget's SNR and adds the gray flag; a cut link is cut. `skein-sim check
     --links` prints a gray link's budget followed by `(gray)`. skein-sim sends the flag when it changes, as it sends
     SNRs (ADR-105).
6. **The scenario** (S2.14g): ADR-187's diamond, the link on node 1's route (1–2) turned gray, a probe from 1 to 5.
   Asserted: no loops (04 §6), the diamond's peers, the gray station still a peer. Measured only (ADR-187 item 4):
   node 1's next hop to 5 over time and its route changes per minute (T15), the probe's silences, the gray station's
   failure count. Its times are S2.14g's to derive.
7. **Three PRs** (AGENTS.md: about a day each): this decision and the medium (S2.14c), the event (S2.14f), the scenario
   (S2.14g).

## Findings
- **The gray zone** (Lundgren, Nordström and Tschudin, WoWMoM 2002; Uppsala TR 2002-022): "in such zones data
  messages cannot be exchanged although the HELLO messages indicate neighbor reachability". Its main cause was the
  rate: broadcasts at 1 Mb/s, data faster; besides, hellos have no ACK, so they say nothing of the way back, and they
  are short. In their testbed a gray zone lasted 5–20 s per crossing; neighbour sets, 3 consecutive hellos and an SNR
  threshold raised delivery from 91.9 % to 97.7–99.1 %. Kotz et al. (2003) found about as many wholly asymmetric links
  as symmetric ones; ETX's probes (De Couto et al., 2003) are broadcast and underestimate a link's ACK delivery.
- **Skein's broadcasts invert the rate cause:** they go at 24 Mb/s (04 §4.1), above unicast's lowest rates, so a weak
  link loses them first (ADR-187 item 6). A gray zone in Skein comes from what an SNR does not set: a receiver's ACKs
  lost on the way back, losses that hit long frames, a pairwise key that no longer decrypts after one end re-peered.
- **Where the drop can live:**

  | Where | Matches | The sender's rate control sees |
  |---|---|---|
  | wmediumd, lost on every try, never acknowledged | ACK loss, size, collisions, rates the link no longer carries | retries, failures, `tx_failed` |
  | wmediumd, acknowledged but never delivered | a key mismatch | success: batman-adv V's throughput stays |
  | a node's nft rule after the ACK (Trellis's lab test G8) | the same, with no radio modelled | success |
  | skein-sim's medium | — | — (skein-sim sets an SNR per link; it sees no frame) |

  linkd (S4.08) blocks a neighbour whose transmit-failure ratio is above 50 % for 3 s (04 §13): only the first row
  makes that ratio rise.
- **wmediumd** (the pinned fork with patches 0001–0010): each try of a unicast frame is decided in `medium_link`, which
  holds the whole frame, from the link's SNR; group-addressed frames never reach it, as each receiver gets them or not
  at delivery (`deliver_frame`). So a data-frame check there leaves broadcasts as they were. A unicast frame is
  delivered only once acknowledged, and an ACK follows from the forward link alone (08 §2.3). The gray directions are a
  list of address pairs under the SNR lock, so they outlive a renumbering of stations.
- **What stock Skein will do on a gray link** (Linux 7.4, batman-adv 2026.4, sources read; S2.14g measures it):
  - minstrel_ht gives up on each rate after a few failed updates and reports no throughput once every rate is under
    10 % success; Linux ≥ 7.3 then estimates the expected throughput from the last transmit rate (`sta_set_sinfo`,
    "useful for mesh implementations"): about 5.8 Mb/s at MCS 0, never 0. batman-adv's average takes 1/8 of each ELP
    sample (half a step in about 2.6 s), so the gray link's metric falls towards that floor.
  - batman-adv keeps the neighbour (its ELP broadcasts arrive) and its OGMs keep coming through the gray link, so the
    5-sequence-number lag that ends a dead link's route never comes: it leaves the link only when another path scores
    higher, within an OGM interval of the crossing. With no other path the route stays and the data is lost.
  - mac80211 breaks HWMP paths after about 23 failed frames, which `mesh_nolearn` makes moot; its loss event fires
    after 50 lost frames, and wpa_supplicant acts on it only for an AP or TDLS, not a mesh. The peering stays: beacons
    keep the station active.
- **Emulators:** wmediumd upstream's error models apply to every frame alike (its probability matrix to broadcasts
  too), and no fork with a per-frame-class loss was found; ns-3, EMANE and INET give broadcasts a rate of their own, so
  a gray zone follows from their error models; CORE applies one loss to all packets.

## Why
- **In the medium, never acknowledged:** the radio's gray zone, with the failures every layer above sees, and the
  signal linkd is built on.
- **Every try, data frames only:** the gray zone's definition, with no value to invent; management frames passing keep
  the peering, as in the field.
- **A list of pairs, in any mode:** the drop acts on frames, not on the link model, and survives a station's
  renumbering.
- **Three PRs:** each under a day, the medium first so the event has something to drive.

## Rejected alternatives
- **A node-side nft rule:** no radio modelled; rate control sees success, linkd's failure ratio never rises.
- **skein-sim's medium:** skein-sim never sees a frame.
- **"Acknowledged but never delivered" besides:** a key mismatch is a fault of its own; it fools batman-adv V
  indefinitely, and a task that needs it can add a second mode.
- **A per-try loss parameter:** behind the retries a loss under about 90 % a try mostly disappears; the plan gives no
  value.
- **All unicast frames:** re-peering and block-ack setup would fail too, closer to a link dead to unicast.
- **A one-way option in the event:** a new concept for link events; the wire message allows it later.
- **A VM test of its own:** ADR-162's job cap; `vm-wmediumd` and `vm-sim-events` carry the checks.

## Consequences
- **Files:** `nix/pkgs/wmediumd/patches/0011-Lose-a-gray-link-s-unicast-data-frames-never-acknowl.patch` and its
  `patches.nix` row; `nix/tests/vm/wmediumd.py` (the gray subtest, a gray link in error-probability mode, the unknown
  station's reply), `wserver.py` (`gray`), `wmediumd.nix`'s header.
- **Plan text:** 07 §5.2 (`wmediumd`'s row); 08 §2.3 (the gray link), §2.5 (`gray-zone`), §4 (`wmediumd`'s row);
  12 §5 (S2.14c, S2.14f, S2.14g).
- **Costs:** `vm-wmediumd` runs about 20 s longer (its gray subtest 13 s, the error-probability mode's 5 s).
- **Risks:** wmediumd's per-try check reads the frame's type on every unicast try, a list walk of the gray directions
  (none or a few) under the lock it already holds.
