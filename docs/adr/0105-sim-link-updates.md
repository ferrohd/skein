# ADR-105 The simulator's links follow the nodes: one-way SNRs at 10 Hz, set before the boot, card_max over nl80211 **[Amended by ADR-107: item 3, link events; ADR-124: item 3, the time a tick sets; ADR-125: item 2, pairs across bands cut in the configuration; ADR-130: item 2, every pair left at the default cut in the configuration]**

- **Status:** Accepted
- **Date:** 2026-12-21
- **Amends / supersedes:** ADR-091 item 6 (what t = 0 is); 08 §2.1, §2.3, §4; 12 §5 (S2.08)
- **Issue / PR:** #34 (S2.08)

## Decision
Owner decisions while planning S2.08.
1. **One message: `ONE_WAY_SNR_UPDATE`** (ADR-087), one per direction, as the link budget gives each direction
   (ADR-101).
   - **The other messages don't apply:** a run's wmediumd is in SNR mode, which answers `ERRPROB_UPDATE` and
     `POSITION_UPDATE` with "wrong mode" (08 §2.3). The 12 row that listed them is amended.
   - **Connections:** the updates go over a connection of their own to the wserver socket. The held connection of
     ADR-096 item 5 stays idle, so a read on it can only be wmediumd closing it.
2. **Every link is set before the containers boot,** once every radio exists: each direction of each pair of radios
   whose bands run on the same channel, at the t = 0 positions. A setup that cannot set them fails like any of its
   steps, and what was built is removed.
   - **Left at wmediumd's default SNR (30 dB):**
     - pairs on different channels: hwsim keeps frames on their channel (08 §2.3);
     - a band that is down: its radio has no interface;
     - pairs across bands, and a node's two radios.
3. **10 Hz, changed links only.** Every 100 ms the testbed computes every link at the run's time and sends only the
   directions whose whole-dB SNR changed. A missed tick is skipped, not made up.
   - **No "cut" value:** the budget's low SNRs remove a link. The fork drops a group-addressed frame below −90 dBm
     (`CCA_THRESHOLD`, an SNR under 1 dB), and a unicast frame fails with the error probability at the link's SNR.
   - **A failed update ends the run** with an error, after the testbed is removed, as a stopped medium does.
4. **t = 0 is when the hold starts,** once every container has booted. The scenario's duration, and the nodes'
   movement, count from there. Until then nodes stand at their t = 0 positions, where their links were set.
5. **`card_max` is what each radio reports over nl80211** (05 §2.3, ADR-101 item 3).
   - **How it is read:** with nl80211's wiphy dump (`wl-nl80211`'s messages, on the testbed's generic netlink socket),
     right after the radio is created in simhost's namespace, for the channel its band uses.
   - **What it is:** the channel's `NL80211_FREQUENCY_ATTR_MAX_TX_POWER`, rounded down to whole dBm, since the card
     allows no more.
   - **Errors:** a channel that is missing, disabled or has no power fails the setup.
   - **Under simhost's IT regdb:** 20 dBm on `mesh24` (100 mW), 26 dBm on `mesh5` (500 mW, 26.99 dBm, measured in the
     VM test `sim-links`). Both are above etsi's formula (15 and 22 dBm), so a run's links are those of
     `skein-sim check --links`.

## Why
- **One-way updates:** the budget is per direction, and `SNR_UPDATE` would set both directions to one value.
- **10 Hz with changes only:** sampling is simple, and computing every budget at 50 nodes each tick costs little.
  - **Lag:** at most 100 ms behind the tracks, 2.8 m at 100 km/h. That is small next to the mesh's own timers (ELP
    every 500 ms, OGMs every second).
  - **Messages:** a static scenario sends none after t = 0.
  - **Prior art:** Mininet-WiFi pushes updates every 0.1 or 0.5 s; EMANE and CORE usually send locations at 1 Hz.
- **t = 0 after the boot:** a boot takes seconds to a minute at 50 nodes and varies from run to run. Counting from the
  hold keeps a scenario's timeline the same in every run, as its duration already counted.
- **`wl-nl80211`:** rust-netlink's nl80211 crate, of the family ADR-093 chose. It shares `genetlink`,
  `netlink-packet-core` and `netlink-packet-generic` with the workspace, parses the wiphy's bands and channels, and
  radiod will need nl80211 too. With its default features off it brings no runtime of its own.

## Rejected alternatives
- **1 Hz:** up to 28 m of lag at 100 km/h.
- **Exact SNR crossings:** the time each link's whole-dB SNR next changes has a closed form on piecewise-linear
  tracks. It is exact, but much more code for no difference the mesh can see.
- **A scenario key for the rate:** a default the plan does not give, or a key every scenario must set.
- **t = 0 when the links are first set:** a slow boot would eat the start of the scenario.
- **All four messages in the client:** code a run in SNR mode cannot use.
- **Own `GET_WIPHY` parsing:** nested band and channel attributes over a split dump, already in `wl-nl80211`.
- **Sending updates on the held connection:** its reads would then mix replies with wmediumd closing it.

## Consequences
- **Code:**
  - `testbed::wserver` (the request, the reply, the connection);
  - the `Air` port of a started medium, and `Radios::card_max`;
  - `testbed::air` (`LinkUpdates`, `follow`, `UPDATE_PERIOD`);
  - `link::LinkPlan`, the part of the link table that stays fixed for a run;
  - the setup steps `ReadCardMax` and `SetLinks`, and `RunError::Links`.
- **Tests:**
  - **Unit:** the wire bytes and replies (a fake socket server); `card_max` from split dumps; what changes, what is
    left at the default, and what was sent always matching the table; the loop's ticks on a paused clock; the setup's
    order; a run's hold, and its failure.
  - **VM `sim-links`:**
    - `card_max` read before the boot;
    - a station's signal equal to the budget's SNR − 91 dBm on both bands;
    - a node that drives out of range and back loses its link and gets it again.
  - **VM `mesh-3`:** positions make its chain; the manual cut is gone.
- **Docs:** 08 §2.1, §2.3, §4; 12 (S2.08); ADR-091 marked.
