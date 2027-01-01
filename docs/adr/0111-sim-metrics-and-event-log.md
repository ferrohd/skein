# ADR-111 Metrics in the simulator: every node's kernel state each second over netlink, and the events as played, in the run's directory **[Amended by ADR-124: item 8, a late event's `links`; ADR-168: item 2, the stations back to wl-nl80211 with #460; ADR-178: item 2, batman-adv's reader and the stations' parser in `skein-netlink`; ADR-223: item 6, `memory.csv` and `simhost.csv` beside the files]**

- **Status:** Accepted
- **Date:** 2026-12-22
- **Amends / supersedes:** ADR-110 item 8 (what the run's directory holds); 08 §2.1, §2.6, §4; 12 §5 (S2.11: netlink
  instead of `batctl` JSON and `iw`, no survey, the services' `/metrics` moved to the first service that serves them)
- **Issue / PR:** #37 (S2.11)

## Decision
Owner decisions while planning S2.11, and item 2's stations while implementing it.
1. **Netlink in each node's namespace,** not `batctl` or `iw` processes.
   - **Sockets:** made once per node at the start by a thread that enters the node's namespace (`/run/netns/skein-N`),
     as the flows' sockets are (ADR-110), then used from skein-sim's metrics thread.
   - **batman-adv:** its generic netlink family `batadv`, read-only: the originators and the neighbours of `bat0`,
     whose index rtnetlink gives (it changes when a boot makes `bat0` again).
   - **nl80211:** the interfaces through `wl-nl80211`, which skein-sim already uses; each mesh interface's stations
     through the same socket, read by Skein's own code (item 2).
2. **Skein's own code reads batman-adv's replies and nl80211's stations,** in skein-sim: one reader of generic netlink
   attributes, checked by kind and length, nested ones included.
   - **batman-adv:** a dump of two commands and the attributes it reads, the numbers those of the pinned release's
     `batman_adv.h`. It moves into a crate of its own when the first daemon needs it.
   - **Stations:** `NL80211_CMD_GET_STATION`'s dump and the attributes the files hold. `wl-nl80211` (0.9, and
     `netlink-packet-nl80211` up to 1.0.0-rc4) reads `NL80211_STA_INFO_AIRTIME_LINK_METRIC` as a u16, where the kernel
     puts a u32 (`nl80211_send_station`), so it refuses every mesh station. The fix is offered upstream
     ([rust-netlink/netlink-packet-nl80211#9](https://github.com/rust-netlink/netlink-packet-nl80211/pull/9)); skein-sim
     goes back to the crate once a release it can use reads mesh stations.
3. **No survey in the simulator:** hwsim's is invented (`mac80211_hwsim_get_survey`: noise −92 dBm, an eighth of the
   time busy). A channel's busy time comes from the airtime accounting (S2.12).
4. **The services' `/metrics` come with the first service that serves them,** radiod with S3.01 (#283), not in S2.11:
   none does yet.
5. **Sampling:** at t = 0 and then every second.
   - **Order:** every node at once; on a node its dumps one after the other: routes, neighbours, interfaces, then each
     interface's stations.
   - **Times:** each row carries the run's time its dump answered, in seconds to the microsecond, as the flows' rows.
   - **Late:** a second the sampling missed is not made up; the next comes a second after the late one.
   - **Where it runs:** on a thread of its own, with a runtime of its own, as the flows (ADR-110). It starts at t = 0,
     and stops before the testbed is removed, since its sockets are in the testbed's namespaces.
6. **The files,** in the run's `metrics/`. Every MAC comes with its node (`*_node`, 04 §9), empty for an address that is
   no node's.
   - **`originators.csv`:** `t_s,node,originator,originator_node,next_hop,next_hop_node,band,throughput_mbps,
     last_seen_ms`, the best route to each originator.
   - **`neighbours.csv`:** `t_s,node,neighbour,neighbour_node,band,throughput_mbps,last_seen_ms`, every neighbour batman
     hears (ELP).
   - **`stations.csv`:** `t_s,node,band,station,station_node,plink,signal_dbm,signal_avg_dbm,expected_mbps,
     tx_bitrate_mbps,rx_bitrate_mbps,inactive_ms,tx_packets,tx_retries,tx_failed,rx_packets`. `plink` is `iw`'s name
     of the state (`ESTAB`, …); the counters are cumulative, as the kernel keeps them.
   - **`interfaces.csv`:** `t_s,node,band,frequency_mhz,width,center1_mhz`. `width` is the MHz, `20-noht` or `80+80`;
     the channel's columns are empty for an interface on no channel.
   - **Units:** Mb/s in exact decimals: the throughputs, batman's and the expected one, which the kernel gives in
     kbit/s, to three decimals; the bitrates, in multiples of 100 kbit/s, to one. batman keeps its estimate in
     multiples of 100 kbit/s, and puts it in kbit/s in its replies (`throughput * 100`).
   - A column the kernel left out of a reply is empty.
7. **Failures:**
   - **A node off or booting** has no `bat0` and no mesh interface: it gives no rows, which is not a failure.
   - **A dump that fails** is skipped and counted by kind; each kind is logged once a minute with its count and its
     last failure.
   - **The run ends** only if a node's sockets cannot be made at the start, or rows cannot be written.
8. **`events.csv`** in the run's directory: a row per event once done, as its journal line says, and a row per jammer's
   end: `t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note`.
   - `t_s` is the event's time in the scenario, `late_ms` how late it started.
   - `node`, `peer` and `band` are what it acts on: a link's two nodes, the band of a jammer, a radar or a single-band
     link event.
   - `took_ms`, `off_s` and `on_s` are a power event's (ADR-108), `off_s` and `on_s` from t = 0.
   - `links` is how many link directions an event of the medium set.
   - `note` is `end` on a jammer's end and `placeholder` on an event that does nothing yet (the uplink events until
     S6.01).
   - Each row is written out at once. A row that cannot be written ends the run, as a failed event does.
9. **Every file** is made with its header, written out at once, so a run killed before its first rows still leaves
   files that say what they hold.

## Why
- **Netlink, not processes:** a run of 50 nodes would start hundreds of `batctl` and `iw` processes a second, each
  entering a namespace, and their text or JSON would be parsed again each time. A socket per node made once answers
  in microseconds. A reply is checked once, where it enters, and becomes typed values (AGENTS.md).
- **Our own batman-adv code:** `batman-robin`, the one crate, failed vetting (ADR-081). Reading two dumps is a small
  part of the protocol, and its numbers are checked against the pinned release.
- **Our own station code:** no published `wl-nl80211` reads a mesh station. A patched fork would be a git dependency
  to carry in the Nix build; reading the dozen attributes the files hold is less, with the reader batman's replies
  need anyway. Leaving stations out would lose the signals the runs are checked against.
- **Replies recorded from the kernel:** the tests replay batman-adv's and nl80211's own replies, captured with `nlmon`
  in a node's namespace in the VM test `sim-events`. They found what made-up replies could not: batman's throughput
  in kbit/s, the kernel's `NLA_F_NESTED`, which a parsed attribute keeps in its kind, and `wl-nl80211`'s u16.
- **No survey:** numbers hwsim invents would look like measurements.
- **Every node at once, its dumps in order:** a node's dumps share its socket, and a second is long enough for all of
  them.
- **A row's own time:** a node's dumps take a while, so the time the dump answered is the time the row is true.
- **A thread of their own:** as the flows (ADR-110), so the sampling never delays the links' updates or the events.
- **Skipping a failed dump:** a dump can fail while a node reboots and its interfaces go and come; one lost second is
  better than a lost run. A socket that cannot be made at the start is a broken testbed.
- **Each MAC's node:** S2.13 and a reader of the files see the nodes at once, without decoding 04 §9 MACs.
- **The event file now:** ADR-107 left it to S2.11; the report (S2.13) puts the metrics beside the events.
- **`note`:** a jammer's end and its start are both `jam_band`; the note tells them apart, and marks a placeholder.

## Rejected alternatives
- **`batctl` JSON and `iw` output** (12 named them): see *Why*.
- **`batman-robin`:** failed vetting (ADR-081).
- **For the stations: `netlink-packet-nl80211` 1.0's release candidates** (the bug is there too, and they would bring
  release candidates of the whole netlink stack), **a patched fork of `wl-nl80211`**, or **no stations until upstream
  releases a fix.**
- **hwsim's survey:** invented numbers.
- **The services' `/metrics` now:** no service serves them yet.
- **A file per node, or one file for everything:** a file per kind of row keeps one schema per file.
- **Rows at the sampling's tick:** a row's time would not be when it was true.
- **Ending the run on any failed dump:** a reboot would end runs that should go on.
- **Floats for throughputs and rates:** the kernel's integers are exact; a float would not round-trip.

## Consequences
- **Code:**
  - `testbed::genl`: a dump, and `Reader` and `ReplyError`, the reader of a reply's attributes;
  - `testbed::batman`: batman-adv's generic netlink, read-only: `Route`, `Neighbour`, `Throughput`, `BatmanError`;
  - `testbed::metrics`: the `NodeState` and `NodeStates` ports, their netlink adapter in each node's namespace, the
    sampling loop, the rows, and `ThreadedMetrics`;
  - `testbed::events`: `EventLog`, which the play writes each event into, and `PlayError::EventLog`;
  - `testbed::recorder`: `Recorder` and `Recording`, which the traffic and the metrics implement, and `Threaded`,
    which runs either on a thread of its own; `testbed::csv`, the writer they share;
  - `drive` takes the recorders and the event log; `RunDir` makes `metrics/`.
- **Tests:**
  - unit tests of the replies, the kernel's recorded ones among them, the rows and the sampling on a paused clock with
    fake nodes, and of the event log;
  - VM tests: `sim-events` checks the stations' signals against the budget, the cut, the radar's channel switch and
    `events.csv`; `mesh-3` checks node 1's route to node 7 through node 4; `sim-power` checks the power events'
    times in `events.csv`.
- **Upstream:** a fix for `netlink-packet-nl80211`: `NL80211_STA_INFO_AIRTIME_LINK_METRIC` read as a u32, with a test
  from the captured mesh station
  ([rust-netlink/netlink-packet-nl80211#9](https://github.com/rust-netlink/netlink-packet-nl80211/pull/9)).
- **Docs:** 08 §2.1, §2.6, §4; 12 §5 (S2.11); ADR-110 is marked.
