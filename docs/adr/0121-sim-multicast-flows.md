# ADR-121 Multicast flows in the simulator: SA and chat at each EUD's phase, PTT's stand-in taking turns, receivers that never join **[Amended by ADR-140: items 1–5 and 7, `broadcast` to the mesh subnet's broadcast address]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-110 items 9 (the datagram flows' files), 10 (`ptt` before pttd) and 11 (the
  placeholders); adds the purpose `traffic` to ADR-101's `sim-rng-v1`, as ADR-104 added its two; 08 §2.4, §2.6, §4;
  12 §5 (S2.10b)
- **Issue / PR:** #280 (S2.10b)

## Decision
Owner decisions while planning S2.10b.
1. **`cot` and `geochat` take `every_s` and `size_b`, both required:** each EUD of `from` sends a datagram of `size_b`
   (24–1472 B, as UDP `bulk`'s) every `every_s`. The plan sets no rate or size for an EUD's SA or chat, so code holds
   none. References for scenarios:
   - **ATAK-CIV's mesh SA:** "Dynamic" reporting sends every 30 s while stationary, and every 20 s at 1 mph down to
     every 2 s at 30 mph; "Constant" every 3 s.
   - **Sizes:** a self-position report (PLI) is about 578 B as CoT XML, 258 B as TAK protocol v1; a GeoChat message
     about 836–1031 B as XML, 101–141 B as v1.
2. **Each sender's phase:** its first datagram goes a time within its period after the flow's start, drawn from the
   run's seed, so the EUDs of a run do not send in step.
3. **The draws** (ADR-101 item 5): a stream per node of a flow, purpose `traffic`, its parts the flow's index among the
   scenario's `[[traffic]]` tables (u32, little-endian) and the node's ID:
   - a `cot` or `geochat` sender's phase: (word₀ · 2³² + word₁) mod its period in nanoseconds;
   - a `ptt` talker's RTP: its SSRC word₀, its first sequence number word₁'s low 16 bits, its first timestamp word₂.

   `tools/link-budget-reference` draws the same independently; its vectors are golden.
4. **Groups** (04 §9): SA to `239.2.3.1:6969`, chat to `224.10.10.1:17012`, talkgroup n to `239.73.16.n:40000+2n` and
   its RTCP to the port after. Senders send out of their own address (`IP_MULTICAST_IF`; the bound address alone
   already picks the interface, the option states it as pttd's `multicast-iface` does), with TTL 1 (the mesh is one
   subnet; GStreamer's `udpsink` default) and without loopback. The EUDs' flows are unmarked (ADR-110 item 7).
5. **Receivers:** every EUD of the run receives `cot` and `geochat`, but none its own:
   - one that sends IGMP joins the group with a socket bound to the group's address and port (`SO_REUSEADDR`, so flows
     to one group share it);
   - one with `igmp = false` never joins: a packet socket reads the IPv4 packets that reach its namespace, and takes
     the group's datagrams from others. Bound to IPv4 rather than to every protocol, it gets no copy of what its EUD
     sends. No IGMP is sent, and no firewall rule is needed.
6. **`ptt`'s stand-in** (replacing ADR-110 item 10):
   - **Turns:** the talkers take turns in their order in the scenario, one turn every `every_s` from the flow's start,
     each a burst of `burst_s`; a turn the window cuts short stops at the window's end.
   - **RTP** (07 §7.1): from the talker's node, at its management address `10.73.N.1`, marked CS6; version 2, payload
     type 111, a 20-ms frame of 60 B (24 kb/s Opus) 50 times a second, the marker on a talkspurt's first frame;
     timestamps at 48 kHz from the flow's start, continuous through the silences; the SSRC and the first sequence
     number and timestamp drawn per talker (item 3). The datagram header of ADR-110 item 2 starts the payload.
   - **RTCP:** a sender report and a source description (CNAME and NAME `skein-<N>`, a node's name without a
     callsign, 07 §9) at each talkspurt's start and every 5 s in it, to the RTCP port. Its NTP time is the run's time
     from t = 0. RTCP has no rows.
   - **Listeners:** every node of the run joins the talkgroup on `br0`, as pttd will.
   - **The firewall:** a sim node accepts UDP 40002–40033, talkgroups 1–16's RTP and RTCP, until pttd (A2) and
     radiod's nftables (S3.09) take over.
7. **Rows** (amending ADR-110 item 9): every multicast flow is a datagram flow. `seq` counts a sender's datagrams in
   the flow, from 0. A datagram sent to a group has a `sent` row with no receiver; each receiver that gets it writes a
   `received` row.
8. **The VM test `sim-multicast`:** three nodes in a line 150 m apart, the outer two no peers, the far EUD with
   `igmp = false`; SA, chat and PTT between them, and captures of what went on the wire.

## Why
- **No values in code:** the plan sets none for an EUD's SA or chat (AGENTS.md: never guess). ATAK's rate also depends
  on speed and settings, so each scenario picks the case it models from the references.
- **Phases:** real EUDs are not synchronised; in step, every report of a run would collide at the same instant, and
  the airtime and loss would measure that instead.
- **A stream per flow and node:** a draw then depends only on the seed, the flow and the node, so adding a flow or a
  node changes no other's draws (ADR-101).
- **A packet socket for `igmp = false`:** without a join, the kernel delivers no multicast to a UDP socket, while the
  EUD's link still brings what its node forwards. That is what such a phone receives (T22). Blocking IGMP with
  nftables in the EUD would add a rule to every such EUD.
- **Turns in the scenario's order:** a predictable talker per turn, which a scenario sets, and one talker at a time,
  as floor control enforces (07 §7.1).
- **RTP and RTCP as pttd sends them:** the load and the packet types on the air match what the mesh will carry; the
  RTCP's airtime is small (under 100 B a report with its headers).
- **Listening at the nodes:** pttd listens there; the EUDs do not run pttd.
- **The firewall's ports:** NixOS's default firewall on a sim node drops PTT, which the probe run showed (2026-12-24:
  a node's joined socket got no datagram). Only the talkgroups' ports open, and only on sim nodes.

## Rejected alternatives
- **Defaults in code** (for example ATAK's 30 s and 578 B): a value the plan does not set.
- **Every sender in step,** or **phases spread evenly:** the first collides, the second is a pattern no real mesh has.
- **Joining without IGMP** (blocked with nftables, or `force_igmp_version`): more configuration in every such EUD, for
  the same datagrams.
- **Packet sockets at the nodes:** every IPv4 packet the node forwards would be copied to them, heavy at 50 nodes.
- **No firewall on sim nodes:** every port would open, not only PTT's.
- **Random talkers,** or **every talker at once:** neither is how a talkgroup is used.
- **RTP without RTCP,** or **RTCP rows:** pttd sends both, and S2.13 needs no RTCP measurement.

## Consequences
- **Code:**
  - `skein-sim-model`: `Traffic::Cot` and `Traffic::Geochat` hold `Reports` (senders, period, size); `NodeSet` keeps
    the scenario's order; `scenario::traffic::draws` (`report_phase`, `rtp_start`) and the purpose `traffic`;
  - `skein-sim`: `testbed::traffic::multicast` (groups, markings, RTP and RTCP, reading a packet socket); the flows'
    `Setting` (the run's duration, seed and nodes); the `Sockets` port's multicast senders and group receivers, real and
    fake; a `sent` row's receiver as a node or a group.
- **New crates:** none; rustix's `net` feature.
- **Tests:** unit tests of the draws against the reference's vectors, of the packets byte by byte, and of the flows on
  a paused clock over the fake network; the new VM test `sim-multicast`.
- **Docs:** 08 §2.4, §2.6, §4; 12 §5 (S2.10b); ADR-110 is marked.
