# ADR-140 Broadcast flows in the simulator: EUDs send to the mesh subnet's broadcast address, every other EUD receives, batman-adv floods them

- **Status:** Accepted
- **Date:** 2026-12-27
- **Amends / supersedes:** amends ADR-092 items 1 and 4 (a traffic kind at EUDs), ADR-110 items 2 and 9 (its port,
  its file), ADR-121 items 1–5 and 7 (its shape, phase, destination, receivers and rows) and ADR-127 item 4 (whom
  `delivered` expects); 08 §2.4, §2.6, §4
- **Issue / PR:** #419 (S2.27)

## Decision
Owner decisions while planning S2.27.
1. **A traffic kind `broadcast`,** `cot`'s shape (ADR-121 item 1): `from`, a list of nodes with an EUD, attached or
   not; `every_s` and `size_b` (24–1472 B), both required; `name`, `start_s` and `duration_s` as every kind. Its
   refusals are `cot`'s.
2. **Where it goes:** each sender's EUD sends a datagram of `size_b` every `every_s`, the first at its phase in the
   period (`report_phase`, ADR-121 items 2–3), to the mesh subnet's broadcast address, `10.73.255.255`: every host bit
   of 04 §9's `10.73.0.0/16` set (`MESH_BROADCAST`, from `Ipv4Prefix::broadcast`).
   - **The port is the sender's own:** the one the kernel chose for its socket (ADR-110 item 2). No port is set aside,
     and none is guessed.
   - **`SO_BROADCAST`** is set on the sender's socket; without it the kernel refuses the send (`EACCES`). Unmarked, as
     an EUD sends (ADR-110 item 7).
3. **Who receives:** every other EUD of the run, through a packet socket of the IPv4 packets that reach its namespace
   (ADR-121 item 5's `igmp = false` path), whatever its `igmp`. It takes the UDP datagrams to `10.73.255.255` on any
   port from an address other than its own; the flow comes from the datagram's header and the sender from its source
   address, as for `cot`.
4. **Its file:** a datagram flow's (ADR-110 item 9). A `sent` row names no receiver, as a group's (ADR-121 item 7:
   `Destination::Group`, now "every receiver of the flow"); each EUD that gets it writes a `received` row.
5. **`delivered` expects every other EUD of the run,** as for `cot` and `geochat` (ADR-127 item 4).
6. **The VM test `sim-multicast`** runs `broadcast-4` from EUDs 1, 4 and 7, a 64-B datagram each second, from 70 s
   to 85 s, with a `delivered` assert of `rate == 1`, and checks each datagram's rows and its floods on the air.

## Why
- **A flow batman-adv floods:** the multicast flows go as the multicast packet type or as unicast copies (#289),
  so no flow showed a flood. #73 (S5.04) must check broadcasts after reboots in node-churn (#421, decision 6), and
  #40's node-churn and dense scenarios need one.
- **A directed broadcast always floods** (batman-adv 2026.4, Linux 7.3.9):
  - the EUD's route to `10.73.255.255` is a broadcast route: `fib_add_ifaddr` adds it for a /16 whatever the
    address's `brd`, and skein-sim's rtnetlink sets `brd 10.73.255.255` anyway; the frame goes to
    `ff:ff:ff:ff:ff:ff` without ARP (`arp_constructor`);
  - the bridge floods a broadcast to every port, and multicast snooping never applies to it (`br_input.c`);
  - batman-adv skips its multicast optimisation for `ff:ff:ff:ff:ff:ff` (`mesh-interface.c:346`) and sends it as a
    batman broadcast: 3 times on each wireless interface (`BATADV_NUM_BCASTS_WIRELESS`), rebroadcast by every node
    with another neighbour, delivered once by each (its sequence-number window). DAT acts only on ARP and DHCP.
  - The airtime counts each send as `flood` (ADR-113).
- **The sender's own port:** a packet-socket receiver needs no port, but `sendto` needs one other than 0. A fixed
  port would be a value the plan does not set (AGENTS.md); the sender's own is already there, and stays clear of the
  ports 04 §7's bridge filter will drop (67, 68, 137, 138, 1900, 5355), as every kernel-chosen port lies in the
  ephemeral range.
- **10.73.255.255, not 255.255.255.255:** an EUD without a default route (04 §7: no DHCP option 3 by default) cannot
  route the limited broadcast unless its socket is bound to a device; the subnet's broadcast takes its route.
- **Every EUD off a packet socket:** a broadcast reaches every interface of the subnet with no join, as a phone's
  does; the packet socket's path is ADR-121's, tested with packets byte by byte.
- **`rate == 1`:** each datagram crosses a hop in up to 6 sends (3 per band) at the multicast rate, at 150 m.
- **The window, 70–85 s:** in `sim-multicast`, `mesh5`'s links come up at 65–66 s, after its 60-s CAC (runs of
  2026-12-27); a window from 65 s raced them, which its guard caught. The flows' receivers flood their IGMP reports
  when their windows open at 40 s (batman-adv floods a report, `multicast.c:1006`). From 70 s both bands are up and
  the window's floods are the broadcasts'; the test runs 5 s longer.

## Findings (`sim-multicast`, three nodes in a line, 2026-12-27)
- **Each datagram reached every other EUD once,** 90 of 90; the `delivered` assert held at `rate == 1`.
- **On the air, every flood frame was `size_b` + 112 B** (QoS data header 26, mesh control 6, LLC/SNAP 8, CCMP 16,
  batman-adv's broadcast header 14, Ethernet 14, IPv4 20, UDP 8) at 24 Mb/s, one try each.
- **The relay:** node 4 sent 3 frames on each band for each of its own, node 1's and node 7's datagrams: 135 on each.
- **The end nodes** sent 3 on each band for their own and 3 on one band for each datagram from the far end, 135 in
  all: batman-adv looks a broadcast's forwarder up by its address on the outgoing band (`send.c:853-863`), so the copy
  node 4 relayed on one band is sent again on the other. Which band depends on which copy arrives first (45–54 frames
  on `mesh24` and 81–90 on `mesh5` in four runs), so the test counts both together.

## Rejected alternatives
- **A fixed destination port** (9, the discard port of RFC 863; or ATAK's SA port 6969): a value the plan does not
  set, and none is needed.
- **Receivers by IGMP, as `cot`:** a broadcast needs no join; a joined socket would need a port.
- **A new `Destination` for a broadcast's `sent` row:** the CSV would need a marker, and `delivered` treats both
  alike.
- **255.255.255.255:** see *Why*.
- **`rate >= 0.9`** (the test's `NEARLY_ALL`): any loss across 6 sends a hop is a finding.

## Consequences
- **Code:**
  - `skein-sim-model`: `TrafficKind::Broadcast`, `Traffic::Broadcast(Reports)`, its check, `measure`, printout and
    `delivered`'s pairs; `Destination::Group`'s doc;
  - `skein-common`: `Ipv4Prefix::broadcast` and `MESH_BROADCAST`;
  - `skein-sim`: `Sockets::broadcast_sender` and `broadcast_receiver`, the reports job's `Reach`, the packet socket's
    `Takes::Address`, and the fake network's broadcasts (refused from a socket not made to broadcast, as the kernel
    does).
- **Tests:** refusals, text forms, printout, the assert and its verdict; the broadcast address of each prefix length;
  the packet socket's reader on broadcasts; a broadcast flow on the fake network; the VM test `sim-multicast`.
- **Docs:** 08 §2.4, §2.6 and §4; ADR-092, ADR-110, ADR-121 and ADR-127 are marked.
- **Follow-ups:** #73 and #40's node-churn use it after #421 (S3.06b); #427 (S3.08d)'s limits on EUD broadcasts
  will bound its rate.
