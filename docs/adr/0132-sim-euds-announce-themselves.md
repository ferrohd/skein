# ADR-132 EUDs announce themselves in the simulator: a gratuitous ARP reply until their node's translation table holds them

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-110 item 3 (the EUDs' addresses until DHCP: they announce themselves); 08
  §2.1, §4
- **Issue / PR:** #381

## Decision
Owner decision on #381 (2026-12-24): "EUDs announce themselves when skein-sim sets them up (a gratuitous ARP, as DHCP
traffic would, S3.11), so the mesh learns them before any flow." Measured while implementing it (*Why*): an ARP
request never leaves its node, and nothing gets past batman-adv's bridge loop avoidance in the first 30 s or so. So:
1. **What:** a gratuitous ARP reply from the EUD's `eth0` (RFC 5944 §4.6): to Ethernet's broadcast address, operation
   2, sender and target both the EUD's MAC (04 §9) and its address (ADR-110 item 3). Not a request (*Why*).
2. **When:** from the run's t = 0, once every container has booted, so every node's `bat0` and `br0` exist.
   - **Each second** (batman-adv's `orig_interval`, 1000 ms, 04 §5), until the EUD announced itself while its node's
     translation table (TT) already held its MAC; then it is quiet.
   - **Again** whenever its node's TT no longer holds it: after a power-off and boot, whose `bat0` is new, or a silence
     the TT times out.
   - **Unplugged:** an EUD whose end is down sends nothing and tries again each second, so an `eud_attach` needs
     nothing of the play.
3. **How:** skein-sim's announcer (`testbed::announce`) runs with the run's recorders, from t = 0 until they stop.
   - **The TT:** each node's local translations (`BATADV_CMD_GET_TRANSTABLE_LOCAL`), read through the metrics'
     sockets in its namespace (ADR-111).
   - **The announcement:** from a packet socket made in the EUD's namespace, sent to `eth0`'s link address from
     `getifaddrs`. nix, which the workspace has, does both: no new crate, no `unsafe`.
   - **The port** `Announcements`, with a fake in the tests.
   - **Never a failed run:** what goes wrong is counted by kind and logged once a minute, as the metrics' dumps are
     (ADR-111 item 7). An EUD heard is logged ("EUD heard", with its announcements and the run's time).
4. **`sim-traffic` checks** that each EUD is heard before the flows (40 s), and that ARP drops nothing unresolved
   (`arp_cache`'s `unresolved_discards`) from t = 0 to the flows' end. It logs the run's loss counters over that time
   and each flow's losses by second (#381).
5. **S3.11** replaces the static addresses with a DHCP client and the node's server. It decides whether the
   announcements stay: a DHCP exchange in BLA's wait teaches the mesh nothing either (#164).

## Why
- **The blackout** (#381: about a second of the upload lost in about half the runs), measured on 2026-12-24 in the VM
  test `sim-traffic` with patch 0007 (ADR-129), with tcpdump on both EUDs, `usb0`, `bat0` and `mesh24`, against
  batman-adv 2026.4's source:
  - **At 40 s both EUDs ARP each other at once:** the upload from 1 to 4 and the download from 4 to 1 start together,
    and neither node's distributed ARP table (DAT, 04 §5) knows the other's EUD.
  - **Each node's DAT answers the request from the other EUD** for its own EUD, and consumes the request
    (`batadv_dat_snoop_incoming_arp_request`).
  - **Each answer is dropped** as a "doubled ARP reply": its node had just learnt the same address from the other
    EUD's own request (`batadv_dat_snoop_incoming_arp_reply`, `distributed-arp-table.c` 1506–1523).
  - **The retry:** neither EUD got a reply until it asked again 1 s later (the kernel's `retrans_time`), which its own
    node's DAT then answered at once. Meanwhile the EUD's queue of unresolved packets overflowed.
  - **A TT that does not know an EUD** (#381's first finding) loses a reply to it the same way. Whether a run hit
    either depended on what the EUDs had sent before: only their kernels' IPv6 router solicitations, which BLA dropped
    or not depending on when they came.
- **A reply, not a request:**
  - batman holds a broadcast ARP request back 250 ms for DAT (`ARP_REQ_DELAY`), then drops it if DAT has its target by
    then (`batadv_dat_drop_broadcast_packet`). An announcement's target is its sender, which its node's DAT has just
    learnt from it, so the request never leaves the node. Measured: no broadcast of it on `mesh24`, and the other
    node's DAT never learnt the EUD.
  - A reply is flooded, and every other node's DAT takes the sender's address from it
    (`batadv_dat_snoop_incoming_arp_reply`), and consumes it, so no other EUD receives it.
  - With requests every 5 s from t = 0, both TTs held both EUDs by 30 s, and 135 of the upload's 208 datagrams of
    its first second were still lost (`unresolved_discards` 168). With replies, both DATs held both EUDs at 38 s, and
    nothing was lost (`unresolved_discards` 0).
- **Until the TT holds it, not once:**
  - BLA drops every broadcast from the bridge for about 30 s after `bat0` starts, before the TT learns its source
    (`batadv_bla_tx` before `batadv_tt_local_add`, `mesh-interface.c` 281–295; #164).
  - Measured: announcements at 0–20 s never reached a TT; at 25 s and 30 s they did.
  - A TT that holds the EUD is the one sign skein-sim can read that the wait is over: batman's netlink does not
    report BLA's state. An announcement made while the TT holds the EUD passes, and reaches every node.
- **The period:** the TT puts a client it learns in its node's next OGM, every `orig_interval`. Announcing more often
  reaches no node sooner; less often, an EUD is heard up to a period later.
- **Measured with the announcer** (VM test `sim-traffic`, 2026-12-24, alone and with four busy loops on simhost's two
  vCPUs during the flows):
  - each EUD heard at 32.0 s, after 33 announcements; the 32 that BLA dropped never reached the air (`bat0` counts
    them in its `tx_dropped`);
  - the upload delivered 4164 to 4167 of its 4167 datagrams in three runs, alone and loaded, none lost in its first
    second; with patch 0007 alone, 96.0 % and 97.7 %, every loss in the first second (167 and 94 datagrams);
  - `unresolved_discards` stayed 0.

## Rejected alternatives
- **An ARP request (RFC 5227's announcement), or `arp_notify`:** DAT keeps a request from leaving its node (*Why*).
  `arp_notify` also sends only when the EUD's end comes up, before its node's bridge exists.
- **Once, when the testbed is up:** BLA's wait drops it.
- **For a fixed time after the boot** (BLA's three periods of 10 s): batman's internals, and the wait starts with
  `bat0`'s first frame, not with the boot.
- **Each second for the whole run:** a flood per EUD a second through the whole mesh, which the airtime would count
  (T11).
- **An IPv6 unsolicited neighbour advertisement:** DAT is IPv4's, and BLA drops multicast the same way.
- **BLA or DAT off in the simulator:** 04 §5 and #164 decide those; the simulator runs the node's configuration.
- **Flows that do not start together:** they would hide what the mesh does instead of setting the EUDs up as they will
  be.
- **`arping`:** a process per announcement; the testbed shells out nowhere.
- **A packet crate (`pnet`):** nix, already in the workspace, has `getifaddrs` and `sendto`.
- **Hooks in the play for `eud_attach` and power events:** reading the TT covers them.

## Consequences
- **Code:**
  - `testbed::announce`: the frame, each EUD's turn, the announcer and its simhost port;
  - the port `Announcements`, `PortError::Announce`;
  - `batman::local_translations` and `local_clients`, `NetnsState::local_clients`;
  - `checks.header-numbers` reads `if_arp.h` too.
- **Tests:** the frame byte by byte, every turn, the announcer on a paused clock over a fake, the kernel's recorded
  local translations; the VM test `sim-traffic`.
- **On the air:** one or two announcements per EUD heard, each flooded as batman floods (three times on each wireless
  interface, 04 §5), and counted in the airtime's floods. `bat0`'s `tx_dropped` counts the ones BLA drops, about 30 per
  EUD per boot.
- **#164:** if BLA goes off where no wired LAN is bridged, the first announcement passes at t = 0.
- **Docs:** 08 §2.1, §4; ADR-110 is marked.
