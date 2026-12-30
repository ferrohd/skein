# ADR-134 Link, channel and airtime-category metrics for asserts; fragments and multicast copies in categories of their own **[Amended by ADR-172: item 3, gossip split by envelope too]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-113 item 3 (the categories: `fragment` out of `data`, `multicast-copy` out of
  `multicast`) and ADR-133 item 1 (what S2.13d holds); 08 §2.4, §2.6, §4; 12 §5 (S2.13d)
- **Issue / PR:** #401 (S2.13d)

## Decision
Owner decisions while planning S2.13d.
1. **The metrics of links and channels,** from each node's dumps of its mesh interfaces (`interfaces.csv`) and of each
   interface's stations after it (`stations.csv`), one a second (ADR-111). A node that is off or booting has no
   interface, and gives no sample. Selectors: `node` and `band`, as the files' columns.
   - **`peers`:** per interface dump, the established peers (`ESTAB`) of its node's next dump of that interface's
     stations: those before its next interface dump; 0 without any.
   - **`on_channel`** (rate): per interface dump, whether it is on a channel (T24: `mesh5` down).
   - **`channel_mhz`:** per interface dump on a channel, its primary frequency; `band` is required. The whole mesh
     on a pair is `min == max` in a window.
   - **`channel_move_s`:** for each `radar` (on its node's `mesh5`), if that node was on a channel at its last dump
     before the radar, the time from the radar's start to its first dump on another or on none, until its next radar
     or the window's end; infinite if none is. A missing dump is no move. It is EN 301 893's Channel Move Time, 10 s
     at most (T24). Only the radar's node: a neighbour's move is judged with `channel_mhz`.
2. **The metrics of airtime categories,** from `airtime.csv`, each band-second of `channel.csv` a sample, 0 in a
   second without frames of the category. Selectors: `category` (required, one), `node` (the transmitter) and
   `band`.
   - **`frames`:** the category's frames (T25's fragments, T7's floods and multicast envelopes).
   - **`airtime_pct`:** its airtime in percent of the second, exact to the µs as `channel.csv`'s shares (T11's
     breakdown by category).
3. **Two categories split** (amending ADR-113 item 3):
   - **`fragment`:** a batman-adv fragment (`BATADV_UNICAST_FRAG`), out of `data`. T25 asks for none, and on the air
     every hop's are counted. batman-adv's `frag_*` counters are read only by `ethtool -S`, an ioctl that would take
     unsafe code, which the workspace denies.
   - **`multicast-copy`:** a unicast copy of a packet to a group, out of `multicast`, which keeps batman-adv's
     multicast packet type. T7 asks for the delivery mode; #289 asks which envelope batman-adv 2026.4 picks.
   Both count in the rest of the airtime, beside control and floods, as their old categories did.
4. **The categories in the model:** `AirtimeCategory` and its share move to `skein-sim-model`'s `records`, so a
   scenario's `category` is checked when it loads, against the names the testbed writes. The peer link's states
   (`PeerLink`) move there too.
5. **Not judged:**
   - **EN 301 893's Channel Closing Transmission Time,** the node's transmissions after the radar: airtime is counted
     per band and second, and a node that moves within a second cannot be split between its two channels.
   - **The channels' DFS states** (CAC, non-occupancy) from nl80211: `on_channel` and `channel_mhz` judge T24.
6. **VM tests:**
   - **`sim-events`:** its radar's Channel Move Time, the pair before it, `mesh5` on its channel, one peer each, and
     one assert built to fail: node 4 on the radar's channel again;
   - **`sim-tls`:** T25: every session completes, and no fragment is sent on the air;
   - **`sim-airtime`:** the talkgroup's short datagrams in the multicast packet type, its long ones as unicast
     copies.

## Why
- **The dumps' own times:** an interface's stations are dumped after it, so the next interface dump bounds them.
  The rows say when each dump answered, and no clock is guessed.
- **No sample for a missing interface:** a node that is off is judged by its power events and routes; counting it
  off its channel would make T24's assert fail for a reboot.
- **The radar's node alone:** EN 301 893 times the move of the device that detected the radar.
- **On-air fragments:** what T25 forbids is fragmentation on the radio, which every forwarding hop does or does not.
- **Splitting `multicast`:** the two envelopes cost the air differently (one copy per subscriber from the source,
  or one per next hop with the destinations in it); counted together, neither T7 nor #289 can be answered.
- **Zero seconds from `channel.csv`:** it has every band each second, so `max == 0` means none in any second, not
  none in the seconds that had some.

## Rejected alternatives
- **batman-adv's fragment counters:** item 3.
- **Every node's time off the radar's channel:** a neighbour that does not follow is the "scatter" T24 forbids,
  which `channel_mhz` shows.
- **A list of categories in one assert:** each category is its own assert; sums blur which envelope a packet took.
- **The DFS states now:** a dump of every channel's state each second, which no assert needs yet.

## Consequences
- **Code:**
  - `skein-sim-model`:
    - the metrics `peers`, `on_channel`, `channel_mhz`, `channel_move_s`, `frames` and `airtime_pct`, with
      `Interfaces` and `OfCategory`;
    - `verdict::radio`;
    - the records `InterfaceSample`, `StationSample` and `AirtimeSample`, and `AirtimeCategory` with its shares and
      `PeerLink`, moved from `skein-sim`.
  - `skein-sim`: the readers of `airtime.csv`, `stations.csv` and `interfaces.csv` beside their writers; the
    classification of fragments and multicast copies.
- **Tests:**
  - unit tests of each metric on hand-made rows, of the refusals and of the readers;
  - `skein-sim assess` on hand-made files;
  - the VM tests of item 6.
- **Docs:** 08 §2.4, §2.6, §4; 12 §5 (S2.13d); ADR-113 and ADR-133 are marked.
