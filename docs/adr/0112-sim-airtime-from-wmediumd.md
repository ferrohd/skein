# ADR-112 Airtime in the simulator: wmediumd's frame records, 802.11's TXTIME, each frame by its transmitter and kind each second **[Amended by ADR-113: items 2, 5, 6; ADR-117: item 3, one BCC encoder's tail; ADR-136: item 2, a record once the frame's tries ended; ADR-174: the beacon rate of its first runs]**

- **Status:** Accepted
- **Date:** 2026-12-23
- **Amends / supersedes:** ADR-087 (a sixth patch, frame records); ADR-096 (the wmediumd unit's `-f`); ADR-110 item 8
  (the run's directory); 08 §2.1, §2.3, §2.6, §4; 12 §5 (S2.12 split into S2.12a and S2.12b, its "from the hwsim
  monitor" replaced; S2.13)
- **Issue / PR:** #38 (S2.12a)

## Decision
Owner decisions while planning S2.12.
1. **S2.12 in two parts:**
   - **S2.12a:** wmediumd's frame records, each frame's airtime, the 802.11 header's categories and each band's busy
     time;
   - **S2.12b** (#286): the data frames decrypted, batman-adv's packets told apart, and the control airtime per band
     (REQ-NET-06).

   S2.13 depends on both.
2. **Each frame's record comes from wmediumd,** not from hwsim's monitor `hwsim0`. Skein's patch 0006 adds `-f PATH`:
   for each frame it queues, wmediumd sends one datagram to the Unix socket `PATH`, without waiting.
   - **The record** (`frames.h`, little-endian, version 1):
     - when the frame starts on the medium (`CLOCK_MONOTONIC`) and the time wmediumd charges for it;
     - the frequency, the transmitter (the frame's second address), the `HWSIM_TX_*` flags and the signal;
     - each rate tried, up to 4: hwsim's rate index and flags, the tries, and wmediumd's TXTIME of one try;
     - the frame's length and its first 256 bytes.
   - **Lost records:** a reader that falls behind loses records, and the next record of the band says how many; the
     medium never waits. Without a reader nothing is counted.
   - **Sizes:** wmediumd's send buffer is 16 MiB (`SO_SNDBUFFORCE`, some 16 000 records in flight), and simhost
     sets `net.unix.max_dgram_qlen` to 16384.
   - **On simhost:** the wmediumd unit runs with `-f /run/wmediumd/frames.sock`.
3. **A frame's airtime** is each try's PPDU, TXTIME of the frame and the 4-byte FCS the kernel's frame lacks, at that
   try's rate (802.11-2020: 15.3.6 and 16.2.4 DSSS, 17.4.3 OFDM, 19.4.3 HT-mixed, 21.4.3 VHT, with 2.4 GHz's 6-µs
   signal extension).
   - **An acknowledged frame** also has a SIFS (10 µs on 2.4 GHz, 16 on 5 GHz) and the ACK (14 bytes), at the control
     response rate (10.6.6.5.2):
     - the highest basic rate (the profile's `basic_rates_mbps`, 04 §4.1) at or below the frame's last rate, or its
       non-HT reference rate for an HT or VHT frame, in its modulation class;
     - else the class's highest mandatory rate at or below it.
   - **Acknowledged** frames are the management and data frames to one station whose record says ACK. wmediumd sends
     each MPDU as a PPDU of its own (ADR-087), so a frame under Block Ack gets an ACK too.
   - **Not counted:** medium access (AIFS, backoff) is no transmission.
4. **TXTIME is checked twice:**
   - skein-sim computes its own and compares it, without the FCS, with wmediumd's value of each try; a difference is
     logged;
   - the tests replay the durations of the independent reference `tools/wifi-rates-reference` (its `--txtime`, the
     fixture `wifi-txtime-v1.json` in `nix/fixtures.nix`).
5. **S2.12a's categories,** from the 802.11 header, which stays in the clear:
   - `beacon`;
   - `peering`: SAE's authentication frames and the self-protected action frames;
   - `management`: any other management frame;
   - `group-data` and `unicast-data`: data frames by their receiver;
   - `other`: control frames and data frames without data.

   CCMP encrypts a data frame's body (04 §4.1: SAE and CCMP-128 on every band), so batman-adv's packets are S2.12b's:
   each node's keys read from mac80211's debugfs, a frame's first bytes decrypted in counter mode without checking its
   MIC.
6. **The files,** in the run's `metrics/`. A frame counts in the second it starts in; `t_s` is the second's start.
   - **A frame's band** is its radio's: the band of the transmitter's 04 §9 address, else of the frequency. hwsim's
     radios scan every band they have (96 frames on 6 GHz channels in a first run's first minute), and a radio's scan
     keeps its own band's medium busy (ADR-096). The PHY's rules (DSSS or OFDM, signal extension, SIFS) follow the
     frequency.
   - **`airtime.csv`:** `t_s,band,node,category,frames,tries,bytes,airtime_us`, a row per band, transmitting node and
     category with a frame in the second. `bytes` are the frames' lengths without FCS.
   - **`channel.csv`:** `t_s,band,frames,busy_us,busy_pct,missed`, every band every second. `busy_us` is the airtime
     of every frame; `busy_pct` its share of the second, exact to its µs; `missed` the frames not accounted (records
     lost, or late).
   - **Writing:** a second is written 2 s after it ends; a record is sent when its frame is queued, at or before its
     start. When the run stops, the records received are accounted and the rest written.
   - **Under saturation** a second's busy share can pass 100 % by at most the frame that starts it and ends after it.
7. **The recorder:** a third one beside the traffic and the metrics (ADR-110, ADR-111), on a thread of its own with a
   runtime of its own.
   - It binds the socket at t = 0; records of frames that started before are not the run's.
   - A record that is no frame's, or a TXTIME that is not wmediumd's, is counted by kind and logged once a minute
     with the last of its kind.
   - It stops by finishing what it received, then removes the socket.

## Why
- **Not `hwsim0`:**
  - in wmediumd's mode, hwsim copies a frame to its monitor when the frame's tx status comes back
    (`hwsim_tx_info_frame_received_nl`);
  - the radiotap rate is the first rate-table entry's, and none for HT or VHT (`mac80211_hwsim_get_tx_rate`);
  - there are no tries.

  Every frame sent at an HT or VHT rate (unicast data, ELP probes) would have no airtime.
- **wmediumd decides each frame's tries,** so it knows them all. Its record is one per frame, not one per receiver,
  and short.
- **Datagrams without waiting:** the medium must never slow down because skein-sim does. A record lost is counted, so
  a run with losses says so.
- **The standard's TXTIME with the FCS:** what a monitor-mode capture sees on hardware (R.8, 08 §5), and what 04 §12's
  model counts.
- **Two TXTIMEs:** skein-sim decodes each rate anyway, for the ACK's rate. Two independent implementations, each
  checked against the reference, catch a mistake in either.
- **The ACK by 802.11's rule:** with Skein's basic rates (6/12/24 Mb/s) the ACK to a fast frame goes at 24 Mb/s, not
  at the 6 Mb/s wmediumd charges.
- **Per node and category:** T11 counts the K nodes in mutual range (REQ-NET-06); one medium per band (ADR-096) has
  every node in it, so the sums per node let S2.13 count any K.
- **Two parts:** the decryption is a piece of its own, and S2.12a stands without it.

## Rejected alternatives
- **`hwsim0`,** as 12 had it, **or hwsim's monitor with the tx status' rate and tries** (a kernel patch, risk:high):
  a frame's earlier rates stay unknown.
- **Capturing hwsim's generic netlink with `nlmon`:** no patch, but every frame whole and once per receiver, heavy at
  50 nodes with traffic.
- **A radiotap pcapng per try from wmediumd:** a standard format, but more C, and the loss counts and wmediumd's
  values need custom options. skein-sim can write one from the records (a follow-up).
- **A pcapng file as upstream wmediumd's `-p`:** gigabytes an hour at 50 nodes, and a slow disk would slow the medium.
- **wmediumd's TXTIME alone**, and **wmediumd's own charge** (DIFS per try, backoff, an ACK only after a failure): the
  simulator's model, not what is on the air.
- **An open mesh for airtime runs:** no SAE, no CCMP: another network than the one measured.
- **Rows per band only:** no per-node shares.

## Consequences
- **wmediumd:** patch 0006 (`nix/pkgs/wmediumd/patches`), offered to the fork after merge (ADR-087); simhost's unit
  runs `-f`, and simhost sets `net.unix.max_dgram_qlen`.
- **Code:**
  - `testbed::airtime`: `phy` (rates, TXTIME, the ACK's rate), `record` (the records), `frame` (the categories),
    `account` (airtime, seconds), the rows, and `ThreadedAirtime`;
  - `Threaded::spawn_until`, for a recorder that finishes when stopped;
  - `LinkPlan::basic_rates`; `PlayError::Airtime`, `RunError::Airtime`; `Paths::wmediumd_frames`.
- **Tools:** `tools/wifi-rates-reference --txtime` and its fixture.
- **Tests:**
  - unit tests: the reference's durations and hand-worked ones, the ACK's rates, records and frames as wmediumd and the
    kernel write them, the airtime worked out by hand, the seconds and the rows, the loop on a paused clock;
  - VM tests: `wmediumd` checks the records; the new `sim-airtime` checks two idle nodes' frames and their airtime.
- **What the first runs showed** (VM test `sim-airtime`, 2026-12-23, two idle nodes):
  - **Beacons go at the multicast rate.** mac80211 sends a mesh's group-addressed frames, beacons included, at its
    `mcast_rate`: 24 Mb/s (04 §4.1), where 04 §12's model takes the lowest basic rate, 6 Mb/s ("mt76 beacon rate:
    verify"). A beacon of 211 bytes takes 96 µs.
  - **hwsim's beacons come 2 % to 24 % more often** than every 200 TU, likely from mesh synchronisation moving its TSF
    (#287).
  - **The sim's nodes run batman-adv's default intervals,** ELP every 500 ms and OGMs every 1 s, until radiod sets the
    profile's (ELP 1 s, 04 §5; S3). An idle node sends 3 broadcasts and 4 ELP probes a second on each band.
  - **At rest** an idle node keeps each band about 0.13 % of the time; the band with both nodes, about 0.25 %.
- **Docs:** 08 §2.1, §2.3, §2.6, §4; 12 §5 (S2.12a, S2.12b, S2.13); ADR-087, ADR-096 and ADR-110 are marked.
