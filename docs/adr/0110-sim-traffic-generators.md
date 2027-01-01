# ADR-110 Traffic in the simulator: generators in skein-sim, flows with names and windows, measured into the run's directory **[Amended by ADR-111: item 8, the metrics and the events; ADR-112: item 8, the airtime; ADR-120: item 8, the scenario as loaded and its routes; ADR-121: items 9–11, the multicast flows; ADR-126: items 9 and 11, the TLS sessions; ADR-127: item 8, the report and a stopped run's time; ADR-132: item 3, the EUDs announce themselves; ADR-135: item 8, what the run ran on; ADR-140: items 2 and 9, the broadcasts' port and file; ADR-167: item 2, TCP clients unbound; ADR-223: item 8, the memory's files and the boots in `run.toml`]**

- **Status:** Accepted
- **Date:** 2026-12-22
- **Amends / supersedes:** ADR-091 (scenario format: what every `[[traffic]]` table takes, the kind `probe`); ADR-092
  item 1 (the rates, sizes and timing of `probe` and `bulk`); 08 §2.1, §2.4, §2.6, §4; 12 §5 (S2.10 split into
  S2.10a–c, its "iperf3" replaced; S2.12, S2.14)
- **Issue / PR:** #36 (S2.10a)

## Decision
Owner decisions while planning S2.10.
1. **S2.10 in three parts:**
   - **S2.10a:** the generators, the run's directory, static EUD addresses, and the kinds `probe` and `bulk`;
   - **S2.10b:** the multicast flows: `cot` and `geochat` from EUDs, and `ptt`'s stand-in (item 10);
   - **S2.10c:** `tcp_tls` between EUDs. To the internet it comes with S6.02, as `internet` does.

   S2.12 depends on S2.10a; S2.14, whose `dense-N` needs multicast load (T7), on S2.10b.
2. **Generators in skein-sim, in Rust,** not iperf3.
   - **Where they run:** on a thread of their own, with a runtime of their own.
   - **Sockets:** made in an EUD's namespace by a thread that enters it, bound to the EUD's address and to a port the
     kernel chooses. The sender learns the receiver's port in the process, so no port is set aside.
   - **The datagram header** (24 B, big-endian): `SKT1`, the flow's index, the sequence number, and the send time in
     nanoseconds since t = 0.
3. **EUD addresses until DHCP:** skein-sim gives each EUD's `eth0` the first address of its node's pool,
   `10.73.N.100/16` (04 §9), when it makes the EUD link. S3.11 replaces it with a DHCP client.
4. **Every `[[traffic]]` table takes:**
   - `name` (optional): lowercase words joined by hyphens, as a scenario's, unique, at most 251 bytes. Without one it
     is `<kind>-<n>`, the kind with hyphens for underscores, n its position among the tables from 1 (`probe-1`,
     `tcp-tls-4`).
   - `start_s` (optional, default 0): before the end of the run.
   - `duration_s` (optional, above 0): without it the flow runs until the end of the run; past the end it ends with the
     run.
5. **The new kind `probe`:** `from` and `to`, two EUDs. It sends 50 datagrams a second (T3) of 64 B.
6. **`bulk`:**
   - `protocol = "tcp"` (the default): as fast as TCP goes, or no faster than `rate_mbps`, in 1448-B chunks (one
     segment at MTU 1500).
   - `protocol = "udp"`: `rate_mbps` and `size_b` (24–1472 B: the header, up to one 1500-byte frame on `bat0`, 04
     §4.3) are required.
   - A stream that cannot connect, or that closes, is tried again 1 s later; each attempt gets 1 s to connect.
7. **Unmarked:** the generators at EUDs set no DSCP, as a phone sends; the node classes what it forwards (S3.10).
   `ptt`'s stand-in marks CS6, as pttd does (07 §7.1).
8. **The run's directory:** `skein-sim run --out DIR`.
   - **The default:** `/var/lib/skein-sim/runs/<scenario>/<YYYYMMDD>T<HHMMSS.mmm>Z` (UTC), logged at the start.
     S2.17 copies it to `sim/reports/` (08 §2.6).
   - **What it holds:**
     - `scenario.toml`: the scenario as run;
     - `run.toml`: the scenario, seed, node count, duration and skein-sim's version, then the run's t = 0 (RFC 3339,
       UTC) and how it ended;
     - `flows/<name>.csv`: one file per measured flow.
   - **No overwriting:** a directory that holds anything is refused, and no file is written over.
9. **The flows' files:** times are seconds from t = 0, to the microsecond.
   - **Datagram flows** (`probe`, UDP `bulk`): `t_s,event,sender,receiver,seq,bytes,sent_s`, a row per datagram
     `sent` and per datagram `received`. `sent_s` is the received datagram's send time. A datagram the sender's
     kernel refused (an unplugged EUD) has no row.
   - **Stream flows** (TCP `bulk`): `t_s,event,sender,receiver,bytes,reason`, with these events:
     - `connected`;
     - `received`, each second of the window with that second's bytes, and later seconds that still bring some;
     - `closed`, with a reason: `flow-ended`, `reset`, `broken-pipe`, `timed-out`, ….
   - **Writing:** rows reach a writer thread over a bounded channel, and are flushed each second.
10. **`ptt` before pttd** (A2): a voice-like stand-in on the talkers' nodes (S2.10b).
    - **What it sends:** RTP at pttd's parameters (07 §7.1): 20-ms frames of a 24-kb/s Opus payload, CS6, to
      `239.73.16.n:40000+2n`, in the flow's bursts.
    - **Who receives:** every node listens.
    - **Its end:** pttd's `POST /ptt` hook replaces it.
11. **Kinds not generated yet are placeholders:** each logs when its window opens, naming the task that adds it:
    - `cot`, `geochat`, `ptt`: S2.10b;
    - `tcp_tls` to a node: S2.10c;
    - `tcp_tls` to the internet and `internet`: S6.02;
    - `video_source` and `video_subscribe`: A3.
12. **The traffic is part of the run:**
    - it starts at t = 0;
    - a failure (a socket that cannot be made, rows that cannot be written) ends the run as a failed event does;
    - it stops before the testbed is removed, since its sockets are in the testbed's namespaces.

## Why
- **One clock:** every namespace shares simhost's clock, so a datagram's own send time gives its one-way delay exactly,
  and the probe's gaps (T3) are exact. The flows follow the run's timeline, and every file has one schema.
- **Not standard tools:** iperf3 (TCP/UDP), iperf2 (multicast) and irtt (probe) would bring three log formats with
  wall-clock times, and a process per flow. NRL's MGEN, the usual MANET generator, is not in nixpkgs.
- **A thread of their own:** skein-sim's runtime has one thread, and a greedy flow on it would delay the links'
  updates (10 Hz) and the events.
- **Ports of the kernel's choosing:** the plan sets none, and no value is guessed (AGENTS.md).
- **Static EUD addresses:** the flows need them before S3.11. `mesh-3` set the same ones by hand.
- **A small probe:** 64 B barely loads the path it measures, and a gap does not depend on size.
- **Unmarked:** that is what an EUD sends, so the runs exercise the node's classing (S3.10).
- **Windows:** a flow can start once the mesh has formed (about 35 s, #164), or load the mesh only during an event.
- **Rows per datagram:** S2.13 computes gaps, losses and delays from them exactly. A probe writes about 360 000 rows an
  hour.
- **Retrying each second:** a stream starts within a second of its path. The kernel's own SYN retries back off to
  tens of seconds.
- **Directories:** the default names a run to the millisecond, so two runs of a scenario never get one directory.
  Nothing written is overwritten, so a run never destroys another's measurements.

## Rejected alternatives
- **iperf3, iperf2 and irtt** (12 named iperf3), or **packaging MGEN**: see *Why*.
- **The generators on skein-sim's runtime:** a busy flow would delay the links and the events.
- **A DHCP client in the EUDs now:** it would get no lease, and no flow could run, until S3.11.
- **A port per flow, set in the scenario or in code:** values the plan does not define.
- **Rows per second everywhere:** smaller files, but S2.13 could not compute anything finer.
- **A probe sized like a voice packet (160 B), or set per scenario.**
- **Marking each flow by its class** (probe CS0, bulk CS1, SA AF41): the node's rewrite (S3.10) is what is under test.
- **Required names**, or **files named by position only**.
- **TCP's own retries**, or **one connection per flow.**
- **`ptt` as a placeholder until A2:** S9.03's T7 needs two talkgroups' load in M1.
- **Run metadata only with S2.13's report**, and **a directory named to the second.**

## Consequences
- **Code:**
  - `scenario::traffic`: `Flow` (name, window, traffic), `FlowName`, `FlowWindow`, `Traffic::Probe`, and `Bulk`'s
    `BulkLoad` with `Transport`, `Rate` and `DatagramSize`;
  - `testbed::traffic`: the generators, the rows' writer, the datagram header, the schedule, sockets in namespaces, and
    the fake network of the tests;
  - the `Sockets` port, `PlayError::Traffic`, and `drive` taking the run's traffic;
  - `output::RunDir`, and `skein-sim run --out`;
  - the EUD's address on its end of the EUD link.

  `skein-sim check` prints each flow with its name and window.
- **New crates** (ADR-081, in the PR): `csv` (the rows) and `jiff` (UTC times).
- **Tests:**
  - unit tests on a paused clock over a fake network;
  - the new VM test `sim-traffic`;
  - `mesh-3` checks the EUD addresses skein-sim sets instead of setting them.
- **Docs:** 08 §2.1, §2.4, §2.6, §4; 12 §5 (S2.10a–c and the totals, S2.12, S2.14); ADR-091 and ADR-092 are marked.
