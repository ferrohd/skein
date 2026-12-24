# ADR-096 wmediumd per run: one medium per band, started before the radios, a run ends if it stops **[Amended by ADR-112: the unit sends frame records; ADR-125: item 3, links across bands cut]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-090 (the wmediumd unit and what skein-sim writes for it); 08 §2.1–§2.3; 12 §5
  (S2.08)
- **Issue / PR:** #219 (S2.02b), #211

## Decision
Owner decisions while planning S2.02b, and on #211 ("group per channel").
1. **One medium per band.** wmediumd's configuration groups the `mesh24` stations into one medium and the `mesh5`
   stations into another (`ifaces.medium_array`).
   - Every node of a scenario has `mesh24` on 1+5, and `mesh5` on the scenario's pair (08 §2.2), so one medium per
     band is one medium per channel.
   - A scenario that gives nodes different mesh names, whose `mesh5` pairs may differ, still has one `mesh5` medium:
     it over-shares `mesh5` airtime. 08 says so.
2. **The stations** are the radios' 04 §9 MACs, node by node in ID order, `mesh24` then `mesh5` (ADR-090, ADR-093).
   A `uas` node's `mesh5` is listed too: its radio exists.
3. **No links in the configuration.** wmediumd then starts in SNR mode with its default SNR on every link
   (`SNR_DEFAULT`, 30 dB), so every node hears every other. S2.08 sets every link over the wserver socket before the
   containers boot, so the configuration never needs links.
4. **wmediumd starts before the radios**, ready when its start job ends.
   - **Readiness:** the unit's `ExecStartPost` waits for the wserver socket. wmediumd opens it only after it has
     registered with hwsim (`wmediumd.c`, `main`), so `systemctl start` (or its D-Bus job, ADR-097) returns once
     radios made afterwards go through it.
   - **Failure:** a wmediumd that exits first, for example on a configuration it refuses, fails the start.
   - **Only one at a time:** a wmediumd that already runs when a run starts is refused, since its stations came from
     elsewhere.
5. **A run ends with an error if wmediumd stops.**
   - **Why:** hwsim then gives every radio its perfect medium, so the run cannot go on.
   - **How:** skein-sim holds a connection to the wserver socket from the start. wmediumd sends nothing unasked, so a
     read returns only when wmediumd closes the connection; the run is then torn down and fails with "wmediumd
     stopped during the run".
6. **Teardown and leftovers:**
   - teardown stops wmediumd (SIGINT, which removes the socket) after the radios and namespaces, then deletes the
     configuration;
   - a killed run leaves wmediumd running, so `skein-sim clean` and the start of every run stop it and delete the
     configuration.

## Why
- **Media:** in the fork a frame waits for the queued frames of every station of its medium, whatever its channel or
  band (`queue_frame`), and stations the configuration does not group all share medium 0 (#211).
- **Measured** in the VM test `wmediumd` (2026-12-20), with `mesh5` saturated at 6 Mb/s OFDM: `mesh24`'s round trip
  rose from 0.70 to 45 ms under one medium, and stayed at 0.65 → 0.53 ms under one medium per band.
  - Throughput doesn't show it in the VM: wmediumd's single thread, not airtime, limits a fast link (11 Mb/s at HT
    MCS 15), and a second band's frames take that CPU whatever the media.
- **Default links:** they are enough for S2.02c's containers and a single-hop mesh, and need no value the plan
  doesn't give. Cutting every link would need a "cut" SNR, and would hold S2.03 and S2.04 until S2.07 and S2.08.
- **Readiness in the unit:** systemd's start timeout bounds the wait, and a wmediumd that fails makes the job fail,
  instead of a started unit that dies.
- **The run ends:** a run on hwsim's perfect medium measures nothing the scenario describes. A held connection
  learns of it at once, without polling, and S2.08 sends its updates over the same socket.

## Rejected alternatives
- **Per channel at the start:** one `mesh5` medium per initial pair from each node's mesh ID (chan-seq-v1). The media
  would not follow radar moves, and 08 has one mesh per scenario.
- **A carrier-sense patch to wmediumd** (#211 option 2): spatial reuse within a band, but a new patch, and still no
  hidden-terminal collisions.
- **Every link cut until S2.08:** see Why.
- **Leaving wmediumd's death to S2.08:** a run between the two would go on unaware.

## Consequences
- **Code:**
  - `skein_sim::testbed`: the configuration (`WmediumdConfig`), the `Medium` port and its wmediumd adapter over
    D-Bus (ADR-097);
  - the medium joins the run's lifecycle, `clean`, and the hold (`Held::MediumStopped`).
- **Nix:** the simhost module's wmediumd unit gets the readiness `ExecStartPost`.
- **Tests:**
  - **VM `wmediumd`:** the contention check, one medium against one per band;
  - **VM `simhost`:** a refused configuration fails the start;
  - **VM `sim-testbed`:** the configuration and the unit during a run, leftovers, and a run whose wmediumd is killed.
- **12:** S2.08 sets every link before the containers boot.
- **Docs:** 08 §2.1–§2.3; ADR-090 marked. #211 is closed.
