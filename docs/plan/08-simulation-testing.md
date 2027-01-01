# 08 — Simulation and Testing

Revision 2 + Rev 2.1 addendum: native 2.4 + 5 GHz simulation (no HaLow), the same patched batman module (fast repair
Part A) everywhere, one DFS 5 GHz mesh per mesh ID (`mounting` = `ground` | `uas`), an x86 RF bench (WPR) before the
SoM gate, and new tests T22–T30 (ADR-049, ADR-050, ADR-053, ADR-055). Rev 2.2: Mininet-WiFi wmediumd fork, hwsim
radar with `channels=1`, card bench AW7916 + AW7990 with vendor-doc check, fixed video ladder with per-viewer HQ/LQ
selection, EUD services on the anycast service IP, new tests T31–T34 (ADR-061 … ADR-069).

## 1. Test levels

| Level | Where | Scale | Runs |
|---|---|---|---|
| Unit | `cargo nextest` (incl. decision-vector tests of control loops) | — | every commit (CI) |
| In-process | `cargo nextest`: several daemon cores on virtual time, joined by a model of the medium; recorded transcripts and traces replayed into one core (ADR-181, in stages); never instead of a VM or simulator test | the cores of one test | every commit (CI) |
| CI checks | `nix flake check`: Nix assertion tests (T8, T28) | — | every commit (CI) |
| NixOS VM tests | `nix flake check` (QEMU, hwsim) | 3–5 nodes | every commit (CI) |
| Simulator | `nix run .#sim -- <scenario>`: GitHub-hosted runner (nightly) and the owner's 64 GB host (local) | nightly ≈ 20 nodes; 50 nodes locally | nightly (CI) + on demand; 50-node run mandatory before each milestone exit |
| x86 RF bench (WPR) | 3–4 x86 mini PCs + AW7916 and AW7990 cards (card decision at WPR.1), same NixOS modules (`skein.platform = "x86-bench"`), over the air at low power | 3–4 | milestone MR, before G1; afterwards kept as a regression rig |
| Conducted bench | RF rig with per-band attenuator networks (diplexers on card ports 1–2, port 3 to the 5 GHz network, §6.1), 6 eval kits | 6 | per milestone, regression, per release (07 §5.4) |
| OTA bench | indoor/outdoor, low power | 6 | per milestone |
| Field | walking, portable nodes in vehicles, tripods, drone (`uas`) | 6 (v1), more in v2 | M6 |

CI scale policy (owner decision, execution plan `12-execution.md` §4): CI uses GitHub-hosted runners only, so pull
requests run VM tests with 3–5 nodes and the nightly simulator runs ≈ 20 nodes (memory budget ≤ 12 GB on a 16 GB
runner). 50-node runs (REQ-NET-01, T1, T7, T11 at full scale) run on the owner's 64 GB host; the report is attached
to the milestone exit issue as verification evidence.

## 2. Simulator

### 2.1 Architecture

```
x86_64 host (KVM, 64 GB+, 16+ threads)
└─ NixOS VM "simhost" (≈ 48 GB RAM, 14 vCPU)
   ├─ kernel: mac80211_hwsim channels=1   (two radios per node, created per scenario by skein-sim, ADR-090:
   │          2.4 GHz phy → mesh24, 5 GHz phy → mesh5; native bands; channels=1 = no channel contexts, required for
   │          radar simulation; Skein's patched module, which reports A-MPDU tx status, ADR-088, and takes
   │          frames through mac80211's TXQ scheduler, ADR-139)
   │          + the same patched batman-adv module as hardware (fast_repair, 07 §5.2)
   ├─ stock wireless-regdb, country IT     (same channel/DFS rules as hardware)
   ├─ wmediumd, Mininet-WiFi fork        (per-link SNR / error model; frames reach only radios on the same channel;
   │                                      configuration written per scenario by skein-sim; runtime updates over the
   │                                      wserver socket, §2.3)
   ├─ skein-sim                          (per scenario: radios, node namespaces, containers, wmediumd configuration;
   │                                      mobility → propagation → per-link SNR → wmediumd; events; traffic;
   │                                      assertions; report)
   ├─ metrics scraper in skein-sim       (each second, batman-adv and nl80211 over netlink in each node's namespace
   │                                      → CSV, ADR-111) + airtime accounting per frame type (wmediumd's frame
   │                                      records, ADR-112)
   ├─ "internet" namespace               (upstream DHCP/DNS, NAT target, TLS test server for gateway nodes)
   └─ N NixOS containers (systemd-nspawn) = sim nodes, started per scenario from the one `sim-node` system
        - a network namespace of its own, `skein-<N>`, which holds the node's two hwsim radios and its EUD veth
          before the container boots (ADR-093)
        - same `nixosModules.skein` with `skein.platform = "sim"`; its own `/persist/skein/node.toml` with the scenario
          node's settings: node ID, mounting (`ground` → `mesh5` on the hashed DFS pair after CAC; `uas` → `mesh24`
          only), …
        - pttd: ALSA loopback + synthetic PTT via API; videod: videotestsrc + software H.264 (low res), MediaMTX
        - cotd: positions from skein-sim (gpsd fake); eudd gadget off
        - service IP 10.73.255.254 on every container's br0 (kept off bat0, 07 §7.6)
        - gateway nodes: veth `eth0` into the "internet" namespace (uplink up/down/unreachable events)
   └─ "EUD" network namespaces attached via veth as the node's EUD port (configured like usb0):
      10.73.N.100/16 until a DHCP client replaces it (S3.11), announced from t = 0 (ADR-132);
      skein-sim's generators and receivers (ADR-110: probe, bulk, CoT, GeoChat); later a CoT TCP
      :8087 client and an RTSP video client; optional "never sends IGMP" mode
```

simhost knows no scenario (ADR-090, `nixosModules.simhost`): hwsim loads with no radios, and the wmediumd unit waits for
the configuration skein-sim writes to `/run/wmediumd/wmediumd.cfg`. For each scenario skein-sim creates the radios over
hwsim's generic netlink, fills each node's namespace, writes each node's `node.toml`, starts wmediumd and the
containers, and removes it all at the end, so every scenario starts from fresh radios (DFS state lives in each wiphy).

`skein-sim run <scenario> [--nodes N]` first starts wmediumd (ADR-096):
- **Stations:** the radios' 04 §9 MACs, node by node.
- **Media:** one per band, so one band's airtime never delays the other's frames.
- **Links:** the configuration cuts every pair skein-sim never sets, at −10 dB, each with its reason as a comment
  (ADR-125, ADR-130):
  - across bands, a node's own two radios too;
  - with a radio whose band is down, as a `uas` node's `mesh5`, which has no interface;
  - between radios whose bands run on different channels, as nodes with different mesh names.

  wmediumd's delivery ignores the media and the channels, so it would copy each group-addressed frame to those radios,
  which hwsim refuses. Every other link starts at wmediumd's default SNR (30 dB) until skein-sim sets it.

The unit's start ends once wmediumd listens on its socket, so the radios made next go through it. Then it builds node
N's part of the testbed (ADR-093):
- **Namespace:** `skein-<N>`.
- **Radios:** `skein-<N>-mesh24` and `skein-<N>-mesh5`. Each radio's permanent address is the band's 04 §9 MAC,
  which is how the node tells them apart, since hwsim radios support every band. They have one channel and no
  interface, and are destroyed with a netlink socket of their node's, which skein-sim holds (ADR-108).
- **EUD link,** for a node with an `eud`: its EUD port `usb0` (`02:73:00:NN:00:0E`) is a veth whose other end is
  `eth0` (`02:73:00:NN:00:0F`) in the namespace `skein-<N>-eud`, up while the EUD is attached.

Once every node is built, skein-sim writes every node container's files, then boots the containers all at once and
waits until each has booted (ADR-098):
- **System:** each `container@skein-<N>` (NixOS's container template) boots the `sim-node` system that simhost links at
  `/etc/skein-sim/node-system` (`skein.simhost.nodeSystem`), resolved once per run.
- **Network:** the container joins the node's namespace as a private-network container, so it sees exactly its
  radios and its EUD port, with `CAP_NET_ADMIN` and its own network sysctls.
- **Files:** a fresh root per run holds `/persist/skein/node.toml`, with the node's settings, and
  `/persist/skein/mesh-passphrase`, with the run's passphrase: 32 letters and digits, new each run, the same on every
  node, never logged.

Before it touches simhost, `skein-sim run` runs each node's own checks (05 §4) with that system's configuration and
logs what each band would do; a node that cannot read its configuration ends the run.

Until `skein-radiod` configures the node (S3.04, S3.07, S3.08), each container runs a temporary static mesh from its own
configuration (ADR-100): a mesh point on each running band's radio, Skein's wpa_supplicant with the 04 §4.1 settings,
`bat0` (`mesh24` first) and `br0` = `bat0` + `usb0` with `10.73.N.1/16`. `mesh5` joins after its CAC on the mesh's first
pair. To investigate peering, `skein.staticMesh.debug` runs each band's wpa_supplicant with `-dd -t`, its debug log
with message dumps and timestamps, into the journal without journald's rate limit (#278):
- **No keys:** never `-K`, so wpa_supplicant prints no key material and no passphrase;
- **Sim nodes only:** an assertion refuses the option on any other platform.

From t = 0 each EUD announces itself (ADR-132), as its DHCP traffic will once nodes serve it (S3.11): a gratuitous ARP
reply from its `eth0` each second (batman-adv's `orig_interval`, 04 §5), until it sent one while its node's
translation table already held its MAC, and again whenever the table loses it (a power cycle, a timeout). batman-adv's
bridge loop avoidance drops them for about 30 s after `bat0` starts (#164); the one that passes puts the EUD's MAC in
the node's translation table and its address in every other node's DAT, so a flow's first ARP is answered by its own
node. Without it, two EUDs that ARP each other at once lost about a second: each node's DAT answered for its own EUD,
and each answer was dropped as a doubled reply. An ARP request would not do: DAT never lets one whose target it knows
leave the node.

One run holds simhost at a time. It holds the testbed for the scenario's duration or until SIGINT or SIGTERM, then
removes it: the containers first, then every node's interfaces out of their masters, then the radios, every node's at
once, then the namespaces, then wmediumd (ADR-158). A setup that fails removes exactly what it made, so a wmediumd that
already ran is refused and left as it was. If wmediumd stops during a run, hwsim
gives every radio its perfect medium, so the run ends at once with an error. A killed run leaves no radios; the next
run, or `skein-sim clean`, removes its containers and namespaces and stops its wmediumd. skein-sim controls the units
over D-Bus (ADR-097).

Consequences of the shared simhost kernel:
- `fast_repair` is global to all simulated nodes; with/without comparisons (T3, T12) run the scenario once per setting,
  and `skein-sim compare` compares the runs (§2.6, ADR-173).
- All containers share one clock: T20 in sim only checks chrony peering/source selection; offsets are measured on the bench.

### 2.2 Bands, models and fidelity
- `mesh24` and `mesh5` use hwsim's native 2.4 and 5 GHz bands with the real channels: `mesh24` ch 1+5 for every node
  (incl. `uas`); `mesh5` for every `ground` node on the 40 MHz pair selected by the hash of the scenario's mesh ID from
  100+104, 108+112, 132+136, after a 60 s CAC. All `ground` nodes form one 5 GHz mesh; `uas` nodes have no `mesh5`,
  exactly as on hardware.
- Propagation and mobility models are ported from Mininet-WiFi into `skein-sim` (ADR-049); propagation parameters per
  band (path-loss exponent placeholders 3.0 at 2.4 GHz / 3.3 at 5 GHz, shadowing 6 / 8 dB, calibrated by WPR; they
  are skein-sim's defaults, ADR-091); obstacles per scenario (extra dB). Per-link SNR uses each node's EIRP (band limit, antenna gain, TX power formula)
  and position. The link budget (ADR-101), per band and direction:
  - **Path loss:** log-distance from the free-space loss at 1 m and the link's frequency, over the 3-D distance
    between the antennas (nearer than 1 m counts as 1 m).
  - **Ends:** the transmitter's TX power from its own formula, with the `card_max` its radio reports (S2.08), plus its
    antenna gain; each end's declared feed loss counts in full.
  - **Shadowing:** σ times one standard normal per pair of nodes, fixed for the run, the same in both directions and
    on both bands, from the run's seed (`sim-rng-v1`).
  - **SNR:** the received power over wmediumd's noise level (−91 dBm), so a node's RSSI is the received power; whole
    dB.
  - **Airborne links:** the same model as every other link. With the placeholders a `uas` relay loses about 126 dB
    at 700 m, where a line of sight to the air is close to free space (97 dB). A scenario with an airborne relay sets
    the band's exponent in `[bands.<band>]` for all its links, citing the value's source (ADR-102): `mixed` uses
    free space (2.0) on `mesh24`.

  `skein-sim check --node-config DIR --links [--at SECONDS]` prints every link at t = 0, or at that time of the run.
- **Mobility** (ADR-103): every trajectory becomes a track, timed waypoints with straight-line movement between them,
  so a node's position at any time is exact, whatever rate it is sampled at.
  - **Routes:** one GeoJSON LineString, driven at constant speed from `offset_s`; the node stops at its last point.
  - **Local frame:** the plane tangent to the WGS84 ellipsoid at the scenario's `geo_origin` (x east, y north; under
    1 cm of error within 10 km). The Earth's curvature is dropped, as the ground is flat.
  - **Random waypoint** (ADR-104): trips in a straight line to destinations uniform in an area, at speeds and with
    pauses uniform in their intervals, from the node's placement at t = 0; random placement is uniform in an area.
    Both draw from the run's seed by node ID (`sim-rng-v1`); so does a group's draw of its members (ADR-195): each
    node's score, the highest first. What the model does:
    - **Speed:** the time-averaged speed is (max − min) / ln(max / min), below the interval's middle (Yoon, Liu &
      Noble 2003); speeds are above 0, as a minimum of 0 makes it decay to 0.
    - **Density:** nodes gather towards the middle of the area (Bettstetter, Resta & Santi 2003).
    - **Start-up:** the first trips leave from the placements, not from the model's long-run distribution.
  - **Ported:** Mininet-WiFi's models, not its wall-clock ticks. Group movement (squads, convoys) is open (#241).
- DFS: radar events are injected through hwsim debugfs `dfs_simulate_radar`, which requires the hwsim default
  `channels=1` (no channel contexts); hostap's `test_mesh_peer_connected_dfs` is the reference. Every `ground` node is a
  DFS master and runs the same patched wpa_supplicant (07 §5.2) as hardware; CAC (60 s)
  and the 30-min non-occupancy apply as on hardware (scenario time).

  Each node's DFS state is its own, as with a kernel per node. Skein's cfg80211 shares a channel's state only among
  the wiphys of one network namespace (ADR-109); the stock one shares it across simhost's one kernel (ADR-108 item 9).
  - **Radar:** a radar reaches only its node. Its neighbours may still follow its channel switch over the air, as mesh
    peers.
  - **CAC:** each node runs its own.
  - **New radios:** a node's new radio starts with no channel available, as after a power cycle. So a node that is on
    again joins on `mesh5` about 65 s after it boots. Until then, a neighbour whose best route to it went over `mesh5`
    keeps that dead route, as stock batman V does (04 §2.1); fast repair (S5) ends that.

  A node's netlink sockets are its own too. Skein's cfg80211 acts on a released netlink socket only in its own
  namespace (ADR-160). The stock one matches it by port ID on every node, and the nodes' wpa_supplicants often have
  the same port IDs (the same PID in the same second, through libnl). So one node's supplicant exiting took another
  node's band out of its mesh, or left that band deaf to its peers' frames (#563). In `sim-power`, a band taken out of
  its mesh went silent in 20 of 185 CI runs before the fix, and 16 of them passed: wmediumd still acknowledged its
  peers' frames, so they kept it as a peer (#388, #389). `sim-power` now fails a mesh interface that leaves its channel
  or stops beaconing while its node is on the air.
- **Not modelled (bench only):** HE (802.11ax) rates, mt76/ath12k firmware and driver behaviour, real radar detection,
  TX power semantics, adaptivity, thermal effects.
- **HT/VHT rate control** (measured in S1.11, #198): an HT mesh through wmediumd stayed at its first rates (VHT-MCS 1,
  7 Mb/s at SNR 40 dB on 5 GHz HT20, where a legacy-only mesh carries 35 Mb/s). There were two causes, both fixed:
  - **hwsim reported no A-MPDU status,** so minstrel_ht stopped learning once a Block Ack session started, with and
    without wmediumd. **S2.20 (ADR-088):** a patched hwsim reports each frame as a one-frame A-MPDU. Measured on the
    real `mesh24` configuration at 40 dB SNR: from HT MCS 0 (0.98 Mb/s) to HT40 MCS 7 (11.3 Mb/s).
  - **wmediumd treated MCS n as legacy rate n** for the error probability and the airtime, so VHT MCS 8–9 and every
    2-stream rate always failed. It also handed the kernel MCS n as legacy receive rate n, which the kernel rejects
    past the band's legacy rates. **S2.19 (ADR-087, ADR-089):** wmediumd decodes each attempt's HT or VHT rate (MCS,
    streams, width, guard interval):
    - **error probability:** from the MCS's modulation and coding, at the link SNR (over 20 MHz) less
      10·log10(width / 20 MHz) and 10·log10(streams);
    - **airtime:** the standard's TXTIME, with the HT-mixed or VHT preamble;
    - **receive rate:** the legacy rate with the same modulation and coding, else 54 Mb/s.

    Measured in the 04 §4.1 configuration, rate control settles at the model's best rates. hwsim's radios have two HT
    and eight VHT streams, and minstrel_ht uses up to four:
    - `mesh24`: HT40 MCS 15 (300 Mb/s) at 40 dB, MCS 9 (60 Mb/s) at 14 dB;
    - `mesh5`: VHT40 MCS 9 on four streams (800 Mb/s) at 40 dB, MCS 7 (600 Mb/s) at 35 dB.
- **A lost frame of a Block Ack session** (#457, ADR-164): hwsim reports a failed frame without a Block Ack, as
  iwlwifi reports a single frame, so mac80211 sends a BAR, and the receiver's reorder buffer no longer holds the frames
  after it until its timeout, `HZ / 10`. In the experiment `medium-backlog` (§4), the first datagrams after a restore
  waited 19–20 ms instead of 108–109 ms, and on a lossy link 0 and 1 of 24 that got through waited 90 ms or more (two
  runs), where 16 of 17 did.
  - **Its cost:** a BAR per frame given up, with its own 11 tries when the peer is gone: 2.7–2.9 % of `mesh24`'s
    airtime during the experiment's 10-s cut, at most 3.7 % in a second.
  - **Not yet:** mac80211 releases only the frames before a BAR's start sequence number, so the frame at it waits for
    the next frame on its TID: one probe interval, 20 ms, after a restore. mt76 releases from it too (#610).
- **Beacons and mesh synchronisation** (#287, ADR-174): a node beacons once each 200 TU (04 §4.1), as on hardware.
  - **Mesh synchronisation steps often:** mac80211's neighbour offset synchronisation sets a radio's TSF back, by
    11–81 µs a step, when a neighbour's beacons seem to drift. A frame from wmediumd carries no receive timestamp, and
    hwsim stamps a beacon when it hands it to wmediumd, before its wait for the medium, so delivery jitter reads as
    drift and the radios keep stepping back, each after the other. On MT7916 the timestamps are the hardware's and the
    firmware beacons from a template, so it seldom steps.
  - **Fixed:** hwsim beaconed a TBTT twice after each step (Linux 7.2, 933f5bec98a1): 1.19, 1.32 and 1.61 times as many
    beacons as 200 TU gives in runs of 2, 3 and 4 nodes, up to twice as many under load, and exactly as many with no
    peer. Skein's hwsim patch 0004 beacons each TBTT once: a step lengthens one interval by its size, as a timer that
    counts the TSF does.
  - **What remains:** each radio's TSF falls behind over a run, by a step at a time. Every radio starts with the same
    TSF, so every node beacons at the same TBTT, where hardware nodes beacon at phases of their own (#637).
- **What wmediumd still simplifies** (ADR-087, ADR-089):
  - **No MIMO gain:** each doubling of streams costs 3 dB, whatever the receiver's antennas.
  - **No aggregation:** each MPDU is a PPDU of its own, with its own preamble; hwsim reports it as a one-frame A-MPDU.
  - **No HE rates** (above).
  - **Contention:** every attempt costs DIFS plus its airtime. A failed attempt adds an ACK, a retry adds a backoff,
    and so does a station's next frame once one ends, as DCF backs off after every transmission (ADR-163). A
    successful frame pays no ACK. A backoff runs in time, so it can elapse while another station's frame is on the
    air; DCF counts it only while the medium is idle, so on a busy medium the model idles less than DCF. Each MPDU
    pays its own DIFS, preamble and backoff, which hardware pays once per A-MPDU (*No aggregation*). A retry's
    backoff delays only its own frame (ADR-136, ADR-159). Every access category waits DIFS; EDCA gives BE and BK a
    longer AIFS, and VI and VO TXOP bursts (#569).
  - **One airtime per medium:** a try starts once no other try of its medium is on the air, whatever the stations'
    distance; the try ready first goes first (ADR-136). After a frame, its station's access category backs off before
    its next one, so a frame another station queued meanwhile goes first (ADR-163). skein-sim gives each band its own
    medium (ADR-096, #211); without the grouping every station of
    every channel and band would share one. Within a band there is no spatial reuse, and no hidden-terminal
    collisions. A scenario whose nodes have different mesh names, and so perhaps different `mesh5` pairs, still
    shares one `mesh5` medium.
- Fidelity: good for routing, timers, control overhead, multicast, QoS logic, failover/fast-repair, gateway selection
  and DFS coordination; not for absolute range/throughput. Link models are calibrated with WPR and conducted-bench
  measurements (HW-M2/M3).

### 2.3 Dynamic links
skein-sim updates per-link SNR at 1–10 Hz through the wserver socket of the Mininet-WiFi wmediumd fork
(`ramonfontes/wmediumd`, branch `mininet-wifi`; `SNR_UPDATE`, `ERRPROB_UPDATE`, `POSITION_UPDATE` …), packaged in Nix
(07 §5.2). Upstream wmediumd has no runtime link updates (V-SIM-2 closed, ADR-063).

How a run sets them (ADR-105):
- **Before the boot:** once every radio exists, skein-sim reads each running radio's `card_max` over nl80211 (the
  channel's maximum TX power, rounded down to whole dBm). It then sets each direction of every pair whose bands run on
  the same channel with `ONE_WAY_SNR_UPDATE`, at the t = 0 positions. A running radio without a `card_max` fails the
  setup: no link runs without its card's limit, nor at wmediumd's default SNR (S3.02o).
  - **Simhost's IT regdb:** 20 dBm on `mesh24`, 26 dBm on `mesh5` (500 mW), above etsi's formula, so the links are
    those of `skein-sim check --links`.
  - **Never set:** pairs across bands, pairs with a band that is down, and pairs on different channels, which the
    configuration cuts for the run (§2.1, ADR-125, ADR-130). The link plan's channels are fixed: after a radar move a
    node's `mesh5` is on another channel than its peers until they follow, and hwsim refuses the copies between them.
- **t = 0** is when every container has booted: the scenario's duration and the nodes' movement count from there.
- **During the run:** every 100 ms (10 Hz) it computes every link and sends only the directions whose whole-dB SNR
  changed; a static scenario sends nothing more.
  - **Each set is the links at the time it is made,** a tick's or an event's, and none goes back to an earlier time
    (ADR-124).
  - **No "cut" value:** a low SNR removes a link. A node's RSSI is the SNR − 91 dBm, wmediumd's noise level.
  - **A budget that is no finite number** (inputs at the edge of `f64`) is set to −10 dB while it lasts (ADR-130).
  - **A failed update** ends the run with an error.
- **Mode:** the run is in SNR mode, so `ERRPROB_UPDATE` and `POSITION_UPDATE` are not used.
- **Events** (§2.4, ADR-107):
  - **What they do to links is part of the link plan at each time:**
    - **Cut:** a link cut at −10 dB, 10 dB below the SNR at which wmediumd loses every frame (0 dB);
    - **Degraded:** a link with its attenuation on the path;
    - **Jammed:** the links into a jammed receiver with the jammer's power added to their noise.

    Their links are set when the event is done, not at the next tick, and a jammer's end has a time of its own. On
    time, they are the links of the event's own time; late, those of the time it is done, where the nodes are then
    and with every event due by then (ADR-124). Events at 0 s are in the links set before the boot, and
    `check --links --at` shows them.
  - **EUD events** bring the EUD's end of its link up or down, so the node's EUD port gets or loses its carrier.
  - **`radar`** writes to the `mesh5` radio's `dfs_simulate_radar` in hwsim's debugfs.
  - **Uplink events** are logged placeholders until S6.01.
  - **A node's power** (ADR-108):
    - **Off:** a node that is off is off the air: its links are cut, since wmediumd would acknowledge frames to a radio
      that is gone. Its EUD port goes down (its EUD loses its carrier), and its namespace is cleared to what the setup
      made in it: its interfaces taken out of their masters (`bat0`, `br0`), its radios destroyed, then every interface
      but the loopback and the EUD port removed. Out of `bat0` first, a node's radios go in milliseconds: released while
      still in it, each waits about 1.3 s for a reference batman-adv takes on its interface as it goes (#540).
    - **On:** a node is built and booted as the setup did, and its links are set again once it has booted, as its
      peers would otherwise get acknowledgements while it has no interface.
    - **The events:**
      - **`crash`:** off at once, then every process in its container killed;
      - **`node_down`:** a clean shutdown first, then off;
      - **`node_up`:** on;
      - **`reboot`:** off, then on.
    - **Order:** a node's power events and its `radar` take their turn on it, each after the one before is done; no
      other event waits for them.
  - **The log:** skein-sim's journal has a line per event once done, with the run's time and how late it came; a power
    event's also with how long it took and when its node went off and came back on the air. An event that fails ends
    the run.

What the pinned fork does (shown by the VM test `wmediumd`, §4):
- **Stations are interfaces.** wmediumd knows a station by its interface MAC (the 802.11 transmitter address), not by
  the hwsim radio. Its station list therefore holds the 04 §9 MACs of `mesh24` and `mesh5`. It drops the frames of an
  interface it doesn't list.
- **One mode per run,** set by the configuration file:
  - SNR matrix: `SNR_UPDATE`;
  - error probability: `ERRPROB_UPDATE`;
  - path loss from 3-D positions: `POSITION_UPDATE`.

  An `ERRPROB_UPDATE` in SNR mode is answered "wrong mode"; an unknown station is answered "interface not found".
- **`SNR_UPDATE` sets both directions of a link;** Skein's `ONE_WAY_SNR_UPDATE` (S2.18, ADR-087) sets one. skein-sim
  sends an SNR per direction, measured over 20 MHz (ADR-087).
- **Unicast management frames follow the link** (S2.19, #205): they get ACKs, retries and the link's error probability,
  as data frames do. A unicast frame sent without an ACK goes out once. Before S2.19 the fork delivered them whatever
  the SNR (measured: an HWMP action frame delivered at −101 dBm).
- **A gray link** (S2.14c, ADR-204, Skein's patch 0011): `ONE_WAY_GRAY_UPDATE` makes one direction of a link gray, in
  any mode. Every try of a unicast data frame on it is lost, never acknowledged, so its sender retries along its rate
  table and gives up, and its rate control sees the failures; group-addressed, unicast management and control frames
  keep the link's error probability. It is Lundgren's gray zone, broadcasts passing while unicast data fails, which an
  SNR cannot make: Skein's broadcasts go at 24 Mb/s, above unicast's lowest rates, so a weak link loses them first
  (ADR-187 item 6). skein-sim's `link_gray` event drives it (S2.14f).
- **ACKs come from the link alone** (ADR-108 item 1): wmediumd decides a unicast frame's ACK from its link, whatever
  the receiving radio does with the frame.
  - **A sim gap:** a frame that hwsim refused to deliver (to a radio that is idle, not started or on another channel)
    is still acknowledged (#389).
  - **Fixed:** hwsim refused every frame from wmediumd shorter than a 24-byte header, so no BAR (20 bytes) ever
    reached its receiver, while its sender saw it acknowledged. Since #457 hwsim takes frames from 16 bytes, mac80211's
    own minimum (Skein's hwsim patch 0003, ADR-164).
  - **Not a gap:** a rebooted node. On hardware its card ACKs too, with its unchanged MAC (04 §9), so a neighbour's
    stale peering after a reboot is real, not a simulator artefact (04 §13, #367). The stale `mesh5` router it can
    leave comes from batman's restarted sequence numbers, not from ACKs (04 §6.1).
- **The medium is a sequence of tries** (#408, ADR-136, ADR-159, ADR-163, Skein's patches 0008-0010): each medium
  (each band's stations, ADR-096) carries one try at a time, decided from the link when it starts.
  - **Order:** each access category of a station keeps a queue per destination, one for each receiver address and one
    for every group address, and sends each queue's frames in order, a try at a time; the head of each queue contends
    on its own. A frame's first try is ready when the frame before it to its destination ended, each retry at the same
    rate after its backoff, half the contention window, doubling, as the fork charged it. A try takes the medium for
    its DIFS and TXTIME, a failed one for its ACK timeout too. Of the tries waiting, the one ready first goes first,
    then the higher access category, then the frame queued first.
  - **A retry's backoff is its frame's own:** other stations, and the station's frames to other destinations, send
    meanwhile.
  - **A backoff after each frame** (ADR-163): once a frame's last try ended, its access category backs off before the
    first try of its next frame, to any destination: half its smallest window (67 µs for BE), as a first retry's.
    A frame another station queued meanwhile goes first; one queued once the backoff is over goes at once. The
    backoff is idle air, charged to no frame.
  - **Before:** the fork decided every try of a frame when hwsim handed it over and delivered it after every queue of
    its medium. In the experiment `medium-backlog` (§4), a 10-s cut left 13 s of failing frames queued, frames queued
    after the restore arrived 13 s late, and a third node's frames on an untouched link up to 16 s late.
- **hwsim takes frames through mac80211's TXQ scheduler** (#408, ADR-139, Skein's hwsim patch 0002), as a driver
  with a hardware queue does: at most `tx_depth` frames of an access category (4, a module parameter) wait for
  their tx status from wmediumd, and each tx status takes the next. AQL and airtime fairness are on, with each unicast
  data frame's airtime from its tx status' rates. A frame is queued as it is sent, under the lock its tx status takes,
  so hwsim takes every tx status. A frame of a station's management TXQ, such as a BAR, takes the TXQ's access
  category, VO, so AQL refunds the airtime it charged (ADR-164).
  - **So mac80211's queues act:** FQ-CoDel drops what a cut queues, and a dead station's frames, whose retries cost it
    airtime, get fewer turns. hwsim frees no frame waiting for its tx status.
  - **Before:** hwsim handed every frame to wmediumd at once, and freed 100 once 200 waited, which wmediumd still sent.
    In the experiment `medium-backlog` (§4), a sender's frames to a live station waited up to 4.6 s behind those to a
    dead one, and the datagrams of a cut arrived 1–5 s after it.
  - **Before #457:** a management TXQ's frame kept its TID's access category, which AQL refunded, so its airtime
    stayed charged to VO until mac80211 closed VO for the radio, and with it every management frame: with a BAR per
    frame given up, a node that came back after a cut never finished mesh peering.
  - **Not yet:**
    - a sender's frames to a live station wait for one of the `tx_depth` slots when frames to a dead one hold them
      all: up to 44 ms in the experiment's run c, 201 ms before wmediumd queued per destination (ADR-159). MT7916's
      AQL bounds each station instead (#560).
- **Path-loss SNRs at load** (S2.19, #209): the models take the free-space loss at the sender's frequency, which the
  fork learns from the station's first frame. Before S2.19 they read it uninitialised. Now every station starts at
  2412 MHz, 5 GHz ones included, until a position update after its first frame.
- **The socket** is `/var/run/wmediumd.sock`, fixed at build time and reachable by root only, so one wmediumd runs per
  simhost. SIGINT removes it; after SIGTERM the next start replaces it.
- **Frame records** (S2.12a, ADR-112, ADR-113, ADR-136): with Skein's `-f PATH`, wmediumd sends a record of each frame,
  once its last try ended, to the Unix datagram socket `PATH`, without waiting: when its first try started, each rate
  tried with its tries and TXTIME, whether it was acknowledged, and its first 512 bytes. A reader that falls behind
  loses records, counted in the next record of their band, by frequency: 2.4 GHz or other. Without a reader (none bound,
  gone, or shut for reading) records are lost uncounted and the counts are dropped, so a reader that comes later is told
  only of what it missed itself (#362). simhost's unit sends them to `/run/wmediumd/frames.sock`, which skein-sim binds
  for a run.
- **Registration with hwsim.** When the registration ends, hwsim falls back to its perfect medium and logs "switching to
  perfect channel medium". The fork re-registers every 2 s. The registration held while wserver clients came and
  went. hwsim answers a registration while one holds with `-EBUSY`, which wmediumd logs every 2 s as
  `nl: cmd 1, …: Device or resource busy`: harmless (ADR-130).
- **Nothing is lost before the medium** (#381, ADR-129). hwsim hands each frame to wmediumd over generic netlink, and
  drops one that doesn't fit wmediumd's receive buffer (`d_tx_failed` in `ethtool -S`). The fork kept libnl's 64 KiB,
  shared with an ACK of each message it sent: under a TCP download hwsim lost 2.7 % of the frames, and the download
  carried 10.7 Mb/s. Skein's patch 0007 gives the socket 16 MiB and no ACKs: the queue peaked at 785 KB, nothing was
  lost, and the download carried 55 Mb/s. hwsim's errors still come, each logged; an overrun is logged too. The VM
  test `sim-traffic` asserts that neither counter moves.
- **Channel isolation.** Frames reach only radios on the same channel. wmediumd hands a group-addressed frame to every
  station in range, whatever its channel. hwsim drops it for a radio on another channel, and wmediumd logs each drop
  as `Invalid argument`. skein-sim's configuration cuts every pair across bands, with a band that is down, or between
  planned channels, so no copy goes to such a radio (§2.1, ADR-125, ADR-130). What hwsim still refuses: copies to
  radios not yet joined during the boot, between channels after a radar move, and to a `mesh24` radio that goes deaf
  in `sim-power` (#388). Once wmediumd's netlink socket has overrun, libnl drops the error replies, so the log
  undercounts the refusals (#381).

### 2.4 Scenario format (TOML)

A scenario (ADR-091, ADR-092); `skein-sim check <file> [--nodes N] [--node-config DIR]` validates it and prints the
nodes, events, traffic and asserts of a run:

```toml
name = "gateway-failover"          # lowercase words joined by hyphens: names the report directory (§2.6)
duration_s = 600
seed = 42                          # every random choice of a run derives from it
node_count = 20                    # the size by default; `--nodes N` overrides it; needs [[groups]]
geo_origin = { lat_deg = 41.9028, lon_deg = 12.4964 }   # the local frame's (0, 0) on the map; routes need it

[settings]                         # every node's node.toml, with its sections and keys (07 §9)
node.profile = "etsi"
node.mounting = "ground"           # ground | uas (uas → mesh24 only); unset → mesh5 down
mesh.name = "alpha"                # mesh ID suffix; its hash selects the mesh5 pair sequence (07 §7.6)

[bands.mesh24]                     # optional: the §2.2 placeholders otherwise
model = "log_normal_shadowing"     # ported Mininet-WiFi propagation model
pathloss_exponent = 3.0            # placeholder until calibrated by WPR (HW-M2)
shadowing_db = 6
[bands.mesh5]
shadowing_db = 8

[[nodes]]                          # a node with a role, at a fixed ID
id = 1
trajectory = { kind = "static", pos = [0.0, 0.0], height_m = 6.0 }    # metres: x east, y north
[nodes.settings]                   # this node's node.toml over [settings], key by key
radio.mesh24.antenna_gain_dbi = 5.0
radio.mesh5.antenna_gain_dbi = 5.0
gateway.uplink_enabled = true
gateway.bandwidth = "10mbit/10mbit"

[[nodes]]
id = 4                             # portable node carried in a vehicle cabin
trajectory = { kind = "route", file = "routes/convoy.geojson", speed_kmh = 60, offset_s = 0, height_m = 1.5 }
[nodes.settings]
gateway.uplink_enabled = true

[[nodes]]
id = 7
trajectory = { kind = "static", pos = [1200.0, 300.0], height_m = 1.5 }
eud = { attached = true, igmp = false }   # the EUD namespace: plugged in at t = 0, never sends IGMP
[nodes.settings]
eud.default_route = true

[[groups]]                         # the rest of the run, at the lowest free IDs: 2, 3, 5, 6, 8, …
name = "field"                     # optional: tables name a named group's members (ADR-195)
count = "rest"                     # or a fixed number; groups with "rest" share it evenly
placement = { kind = "grid", origin = [100.0, 0.0], spacing_m = 150.0, height_m = 1.5 }   # or chain, or random
# mobility = { kind = "random_waypoint", area = { min = [0.0, 0.0], max = [2000.0, 2000.0] },
#              speed_kmh = [3.0, 6.0], pause_s = [0.0, 60.0] }   # walkers, from their placements

[[events]]                         # at_s from the start of the run; targets: [[nodes]] and named groups' members
at_s = 200
kind = "uplink_down"   # node_down | node_up | crash | reboot | radar | uplink_down | uplink_up | uplink_unreachable
node = 1               # | eud_attach | eud_detach: on one node

[[events]]
at_s = 300
kind = "radar"         # injected on the node's current mesh5 pair; the whole mesh moves to the next hashed pair
node = 1

[[events]]
at_s = 400
kind = "link_cut"                  # link_cut | link_restore | link_degrade | link_gray: both directions
nodes = [4, 7]                     # (link_degrade: + attenuation_db, the loss it adds)
band = "mesh5"                     # optional: the bands both nodes run otherwise (ADR-107)

[[events]]
at_s = 450
kind = "jam_band"                  # a jammer near node 7's receiver
node = 7
band = "mesh24"
interference_dbm = -75             # its power at the receiver, over 20 MHz
duration_s = 30                    # optional: until the end of the run otherwise

[[events]]
at_s = 500
kind = "crash"
node = { group = "field", drawn = 1 }   # the field's first-drawn member; { group, member = "first" | "last" | k }

[[traffic]]                        # flows between nodes, as the events name them
kind = "internet"                  # from node 7's EUD, through a gateway
from = 7

[[traffic]]
kind = "ptt"
talkgroup = 1
talkers = [1, 7]
burst_s = 5
every_s = 30

[[traffic]]
kind = "video_source"              # node 4's camera
node = 4

[[traffic]]
kind = "video_subscribe"           # node 7's EUD opens skein-4
node = 7
source = 4

[[assert]]                         # judged when the run ends (ADR-127)
name = "control-overhead"          # optional: <metric>-<n> otherwise
metric = "control_pct"             # the control traffic's share of each band's airtime, each second
band = "mesh24"                    # optional: both bands otherwise
thresholds = ["avg <= 10"]         # k6's form, each judged on its own: T11 at typical density (REQ-NET-06)
```

How the parts fit (ADR-091, ADR-092):
- **Size:** `[[nodes]]` keep their IDs, and `[[groups]]` fill the run up to N nodes. A group has a fixed `count` or
  takes a share of the `"rest"`. Placements: `chain` (eastwards), `grid` (rows eastwards, stacked northwards;
  ⌈√members⌉ columns unless `columns` is given) and `random` (uniform in an `area`). A group's `mobility` moves its
  members from there. The file is checked once for every size: its default size fits, and each placement keeps the
  farthest member any run can have (253 steps, one node per ID) at finite coordinates. Random-waypoint walks stay
  within the trip limit (ADR-104): a `[[nodes]]` walk and the default run's are checked when the file loads; a run of
  another size whose group walk exceeds it is refused, naming the node.
- **Settings:** a node's `node.toml` is `[settings]`, then its node's or group's `settings`, then its ID. The node's
  own parser checks every key (an unknown key fails the scenario), and `node.id` comes only from the scenario.
  `check --node-config` also runs the node's checks of 05 §4 and reports what each band would do.
- **Targets** (ADR-092, ADR-195): a table names a `[[nodes]]` entry by its ID (never a group member's), or a named
  group's member: `{ group, member }` by its place in ID order (`"first"`, `"last"`, or an index from 0; a chain's
  `first` is its start), `{ group, drawn }` by its rank in the run's draw (each node's `sim-rng-v1` score under the
  purpose `draw`, the highest first; one rank is one node in every table of a run, two are two), and in a list of
  senders `{ group }`, every member. Each run resolves its targets against its own members, then checks its tables as
  below; the default run's are checked when the file loads, at their lines, and a run of another size when it is
  built, which fails naming the first table whose targets name no node then or cannot take it. `skein-sim check`
  prints each member its tables name, with its node in that run.
- **Events and traffic** (ADR-092): each run's, with its targets resolved.
  - **Timeline:** events are taken in time order (file order within one time). Each must fit its targets' state then:
    - a node goes down, crashes, reboots or detects radar only while running, and comes up only after;
    - uplink events need a gateway, EUD events an `eud`; radar, and link events and jammers on `mesh5`, a `ground`
      node;
    - a link is restored only after a cut, degradation or gray link; it turns gray only as propagation gives it, and a
      gray link can be cut, not degraded (ADR-204);
    - jammers on one node and band never overlap.
  - **Flows:** besides those shown, `cot`, `geochat` and `broadcast` (`from = [nodes]`, `every_s`, `size_b`), `bulk`
    and `probe` (`from`, `to`) and
    `tcp_tls` (`from`, `to` = a node or `"internet"`, `every_s`, `size_b`). Flows at an EUD (all but `ptt` and `video_source`) need an
    `eud` on their nodes; `internet` and `tcp_tls` to `"internet"` need a gateway in every run (a `[[nodes]]` entry
    or a group of a fixed `count` with `gateway.uplink_enabled = true`, which must be a boolean); a subscription's
    `source` needs a `video_source`, and may be the subscriber's own node: a viewer at the camera, whose stream stays
    on the node (#312). `bulk`, `probe` and `tcp_tls` to a node join two different nodes.
  - **Names and windows** (ADR-110): every flow may have a `name` (lowercase words joined by hyphens, unique; else
    `<kind>-<n>`, n its position among the flows), a `start_s` (default 0, before the end) and a `duration_s` (else
    until the end).
  - **Rates and sizes** (ADR-110): a `probe` sends 50 datagrams a second of 64 B (T3). `bulk` is TCP unless
    `protocol = "udp"`: TCP as fast as it goes or up to `rate_mbps`; UDP at `rate_mbps` in datagrams of `size_b`
    (24–1472 B), both required.
  - **Multicast** (ADR-121): each EUD of a `cot` or `geochat` flow sends a datagram of `size_b` (24–1472 B) to ATAK's
    SA or chat group every `every_s`, both required (ADR-121 lists ATAK's rates and sizes for reference), the first
    at a phase in its period that the run's seed draws; every EUD of the run receives, an `igmp = false` one without
    joining. A `ptt` flow's talkers take turns in their order, one turn every `every_s` and a burst of `burst_s` in
    it, from their nodes as pttd sends (RTP and RTCP, 07 §7.1); every node receives.
  - **Broadcasts** (ADR-140): each EUD of a `broadcast` flow sends as a `cot` one does, but to the mesh subnet's
    broadcast address, 10.73.255.255 (04 §9), at its own socket's port; batman-adv floods it, and every other EUD of
    the run receives, off a packet socket whatever its `igmp`.
  - **TLS sessions** (ADR-126): a `tcp_tls` flow starts a session every `every_s`, each an HTTPS-like transaction of
    RFC 9411 §7.8 (a full TLS 1.3 handshake, a request, a response of `size_b` bytes, at least 1), both required
    (ADR-126 cites RFC 9411's 1, 16 and 64 KB objects); each must end before the next is due. To the internet they
    come with S6.02.
- **Asserts** (ADR-127, ADR-133, ADR-134) are judged when the run ends, by what it measured (§2.6).
  - **The table:** a `metric`; the `flow` it measures (every flow metric, of a kind the metric measures); `sender` or
    `receiver` to take one node's datagrams or seconds, `node` one node's routes, interfaces or frames, and
    `originator` the routes to one (targets, as the events'; a `[[compare]]` table's `[[nodes]]` only); `event`, the
    kind of event a `reroute_s` or `route_switch_s` follows; `band` for the airtime's, the interfaces' and the
    categories' (both otherwise); `category`, an airtime category; a window, `start_s` and `duration_s`, as a flow's;
    a `name` as a flow's (else `<metric>-<n>`); and `thresholds`. A key its metric does not take is refused.
  - **Thresholds,** in k6's form: `"<aggregation> <comparison> <number>"`, each judged on its own. Numbers (a trend)
    take `avg`, `min`, `max`, `med`, `p(N)` and `count`; yes or no (a rate), `rate` and `count`. `p(N)` is the
    nearest rank, the ⌈N·n/100⌉-th smallest of n samples (0 < N ≤ 100, at most three decimals); `med` is `p(50)`.
    The comparisons: `<`, `<=`, `>`, `>=`, `==`. A threshold without samples fails as `no-data`.
  - **Metrics,** each sample within the window:
    - datagram flows: `delivered` (whether each expected receiver got each datagram sent: a node, or every other EUD
      of the run for `cot`, `geochat` and `broadcast`, every other node for `ptt`), `delay_s` (one-way, RFC 7679),
      `pdv_s` (the delay less the lowest of its sender and receiver, RFC 5481), `gap_s` (each silence between two
      arrivals of a sender and receiver), `reroute_s` (after each event of a kind, the longest silence from the gap
      that spans it to the next such event, infinite without recovery, RFC 6412; from when the event started);
    - `throughput_mbps`: a datagram flow's megabits at each receiver each whole second, empty ones as 0, or a stream
      flow's seconds; `reroute_s` and `throughput_mbps` within the flow's own window too;
    - session flows: `completed` (rate), `handshake_s`, `ttfb_s`, `ttlb_s`, from each session's start;
    - the airtime of `channel.csv`, each band's second: `control_pct` (REQ-NET-06), `flood_pct`, `busy_pct`;
    - routes, from each node's dumps of `originators.csv` (ADR-133), as fine as its sampling: `formation_s` (per
      node, the time to its first table with every other node of the run, T1); `route_switch_s` (after each
      `link_cut` or `link_degrade` of a–b, a's routes through b and b's through a, on the event's band if it has one;
      after each `crash`, `node_down` or `reboot` of n, every other node's routes through n to another originator: the
      time to the first dump with the route another way, until the next such event; infinite if none, a route that
      only vanishes included; T3, T12); `route_changes_per_min` (per route, its changes of next hop or band between
      dumps in a row that hold it, T15); `looped` (rate: each second and originator, whether the next hops of each
      node's last dump in that second run in a loop that shares at least two nodes with one of the second before
      towards the same originator, T12, ADR-205);
    - links and channels, from each node's dumps of `interfaces.csv` and of each interface's stations after it
      (`stations.csv`; ADR-134), no sample while the node is off: `peers` (established peers per interface dump),
      `on_channel` (rate: the interface on a channel), `channel_mhz` (its primary frequency; `band` required),
      `channel_move_s` (after each `radar`, its node's time to its first dump on another channel or on none, until its
      next radar; EN 301 893's Channel Move Time, T24);
    - airtime categories, from `airtime.csv`, each band-second of `channel.csv`, 0 without frames of the category:
      `frames` and `airtime_pct` of one `category` (required), from one `node` or any (T25's `fragment`, T7's
      `gossip-flood` among them, T11).
- **Comparisons across runs** (ADR-173) are written in a comparison file beside the scenarios, and judged by runs that
  ended (§2.6):

  ```toml
  name = "band-gain"                 # lowercase words joined by hyphens: names the report's directory
  [variants]                         # each by the scenario its runs ran: a run's variant is its scenario's name
  dual = { scenario = "band-gain-dual.toml" }        # absolute, or within the file's directory
  mesh24 = { scenario = "band-gain-mesh24.toml" }

  [[compare]]                        # an [[assert]] table's selection (metric, flow, …, start_s, duration_s)
  name = "dual-band-gain"            # optional: <metric>-<n> otherwise
  metric = "throughput_mbps"
  flow = "bulk"
  start_s = 100
  aggregation = "med"                # what of each run's samples is its value, as a threshold's
  variant = "dual"
  baselines = ["mesh24"]             # each judged on its own: the variant must beat every one
  thresholds = ["ratio >= 1.5"]      # ratio or difference, < <= > >=; none: reported only (T3's gain)
  ```

  - **The variants:** no two have one scenario, and every variant's runs have the first's nodes, and its flows with
    their names and kinds in order; each is compared. `fast_repair` and linkd variants get a key matched against a
    run's provenance once they exist (S5, S4).
  - **The statistics:** a run's value is the aggregation of its samples in the window, never pooled across runs; a
    run of the variant and one of a baseline with one seed are a pair (`sim-rng-v1` draws the same for both). The
    ratio is the geometric mean of the pairs' ratios, the difference the mean of theirs, each with Student's t
    interval, whose ends are one-sided 95 % bounds; where a pair's value is infinite, or zero for a ratio, the
    interval is the pairs' own range, and an undefined pair (∞/∞, 0/0) leaves the verdict inconclusive.
  - **Verdicts:** a threshold holds if the whole interval keeps it, fails if none of it does, and is inconclusive
    otherwise; fewer than 3 pairs, or a run without samples, give no data.
- **Defaults:** a route starts at `offset_s = 0` unless given, and an EUD sends IGMP unless `igmp = false`. The mesh
  passphrase is never in a scenario: the testbed makes one per run (S2.02). t = 0 is the start of the run.
- **Arriving later:** anything not described here is refused as unknown until its task adds it:
  - further propagation models: S2.07;
  - obstacles: with the first scenario that needs them.

Trajectory kinds: `static`; `route` (ADR-103), one GeoJSON LineString in the route file (a path within the scenario's
directory: relative, without `..`), driven at `speed_kmh` from `offset_s` with the antenna at `height_m`, and stopping
at its last point; and `random_waypoint` (ADR-104), from `pos` at `height_m`, with destinations in `area`
(`{ min = [x, y], max = [x, y] }`, each side at least 1 m), `speed_kmh = [low, high]` and `pause_s = [low, high]`.

Events (ADR-092, ADR-107):
- **`link_degrade`** adds `attenuation_db` (above 0 dB) to the path loss of both directions of a link, which still
  follows the nodes: it lowers the SNR and raises the loss without killing the station, unless the attenuation is that
  large. A second one replaces the first.
- **`link_gray`** makes both directions of a link gray (ADR-204): every try of their unicast data frames lost, never
  acknowledged, while their broadcasts, unicast management and control frames keep the budget's SNR, so the stations
  and batman-adv's neighbour stay and the data does not get through. `check --links` prints the budget with `(gray)`;
  the testbed sets wmediumd's gray flag of each direction while its budget is a gray link's, not while it is cut or a
  node is off (§2.3).
- **`jam_band`** adds a jammer at `interference_dbm` (finite, at the node's receiver over 20 MHz) to the noise of the
  links into the node on the band, and only those; −81 dBm costs 10.4 dB.
- **`link_cut`, `crash` and `node_down`** kill the station (both cases exercise fast-repair Part A); a `crash` is
  silent at once, a `node_down` shuts the node down first (ADR-108). `uplink_unreachable` keeps carrier and DHCP lease but
makes the gateway's ping targets fail (uplink health, 07 §7.6). `video_subscribe` = the EUD namespace opens the
node-local RTSP URL `rtsp://10.73.255.254:8554/skein-<S>` (07 §7.2).

### 2.5 Scenario library (initial)

One file per scenario in `sim/scenarios/`, sized by `--nodes` where it scales (5 by default, 20 in the nightly, 50
locally; a chain at 3 to 9, ADR-195), a fixed topology at its own size (ADR-187). Each value the plan leaves open is
derived from a criterion written beside it; `checks.sim-scenarios` loads every file at each of its sizes and pins what
it claims of its topology from the link budget, and the experiment `sim-library` runs them at 5 nodes. A comparison
of two of them (ADR-173) is in `sim/comparisons/`. Their asserts judge what stock batman-adv
meets, at the T-tests' thresholds; the rest is measured until its feature comes. In range: an RSSI above the band's
peering threshold (04 §4.1), as mac80211 compares it, with 08 §2.2's placeholders 140 m on `mesh24` and 99 m on `mesh5`
at the median.

| Scenario | Content | Used by |
|---|---|---|
| `cold-start` | `ground` nodes on a grid at typical density (90 m) start together; `mesh24` first, `mesh5` after CAC; every node's formation ≤ 30 s (S2.14a) | T1, T16 |
| `chain-k` | k = N − 1 hops by `--nodes`, 3 to 9 nodes (k = 2…8): 71 m apart without shadowing, the closest with no skip link; TCP from its `first` member's EUD to its `last`'s; dual band, and `mesh24` alone (`chain-k-mesh24`), compared by seed (`sim/comparisons/chain-k.toml`, `sim-chain-k`); `mesh5` alone after #635 (S2.14b, ADR-195) | T2, T3, T25 |
| `grid-walk` | walkers leaving a 65-m grid at 3–6 km/h in a 460-m square, three legs of about 200 s; SA from a walker's EUD (S2.14a) | T7, T15 |
| `convoy-relay` | portable `ground` nodes in vehicles + tripod relay | T3, T6 |
| `partition-merge` | a barbell: two bells, each a full mesh at random in a 65-m square 71 m behind its relay, joined through two fixed relays 71 m apart (pinned: the bar the only link between them); the bar cut for 420 s, past batman-adv's 400-s originator purge, then restored; a probe each way; no loops asserted, the merge measured in RFC 6412's terms (S2.14e, ADR-203) | T4, T16 |
| `node-churn` | `typical`'s grid (no articulation point, pinned); members drawn from the seed restart one at a time, a failure every 90 s from 150 s: 8 reboots of a quiet and a busy node, a crash and a shutdown back after 60 s; every EUD broadcasts every 5 s, the busy node every 1 s besides; probes into the rebooting nodes; all measured, loops too (stock batman loops for a moment, 04 §6.3; S5.04 asserts none) (S2.14d, ADR-201) | T3, T12, T16 |
| `urban-shadowing` | obstacles, marginal links | T15 |
| `drone-relay` | elevated moving relay, mounting `uas` (`mesh24` only) | T3 |
| `marginal-link` | the diamond: the link on node 1's route held 1 dB above each band's peering threshold for 5 min, then restored (S2.14a) | T15 |
| `gray-zone` | the diamond: the link on node 1's route turned gray for 5 min, its unicast data lost while its broadcasts pass (Lundgren et al. 2002; wmediumd's gray link, S2.14c; the `link_gray` event, S2.14f), then restored; dual band, and `mesh24` alone (`-mesh24`), where the other path scores near the gray link's floor; no loops, the diamond's peers and the gray station's peering asserted, node 1's route, its changes per minute and its switch (`route_switch_s` after `link_gray`) measured (S2.14g, ADR-204, ADR-213) | T15 |
| `gateway-failover` | two gateways; uplink pulled and uplink unreachable | T23 |
| `dfs-radar` | `ground` mesh at typical density; radar on node 1 → its channel vacated ≤ 10 s, `mesh24` keeps its traffic (S2.14a); the whole mesh moves along the hashed sequence, no scatter (S4.06) | T24 |
| `dfs-radar-exhaust` | radar on every pair → `mesh5` down + dashboard alarm (S3.06) | T24 |
| `dfs-radar-return` | back to the first pair after the 30-min non-occupancy; ≥ 31 min, local or weekly (S3.06) | T24 |
| `dense` | grid at 45 m: the median node has K ≥ 20 nodes in mutual range, itself included, at N = 50 (the dense case); control share per band ≤ 20 % (S2.14a); T7's load: CoT from every EUD every 30 s, 578 B, delivery measured (S2.14d, ADR-201) | T7, T11 |
| `typical` | grid at 90 m: the median node has K ≤ 8 in mutual range at 20 and 50 nodes (typical density); control share per band ≤ 10 % (S2.14a) | T11 |
| `eud-no-igmp` | EUD namespaces that never send IGMP | T22 |
| `degraded-not-dead` | the diamond: the link on node 1's route degraded 10 dB, out of range on both bands, while its station stays up, restored after a minute; dual band, and `mesh24` alone (`-mesh24`) (S2.14a) | T3, T12 |

The diamond: five fixed nodes, every link but 1–2, 1–3, 2–4, 3–4 and 4–5 cut from t = 0, no shadowing; node 1's
probe reaches node 5 through the nearer relay 2 or the farther 3 (ADR-187).

`eu-duty-cycle` was removed in Rev 2 (HaLow dropped).

### 2.6 Outputs
Per run: CSV of metrics, event log (incl. `mesh5` pair, CAC and radar state per node), airtime per frame type per band
(beacons, ELP broadcast/unicast, OGM, peering, rebroadcasts, gossip), optional pcap from the hwsim monitor, pass/fail
per assertion, flake revision and `fast_repair` setting, Markdown report with plots in
`sim/reports/<scenario>/<timestamp>/`.

On simhost a run writes into its directory (ADR-110): `skein-sim run --out DIR`, by default
`/var/lib/skein-sim/runs/<scenario>/<UTC time to the millisecond>/`, which must not hold anything.
- **`scenario.toml`:** the scenario as run: the text skein-sim loaded, whatever its file holds later.
- **Its route files:** each GeoJSON file the scenario names, as it was read, at its path within the scenario's
  directory, so the scenario runs again from the run's directory. A route file at one of the run's own names
  (`scenario.toml`, `run.toml`, `run.toml.new`, `flows`, `metrics`, `events.csv`, `report`) or under one is refused
  before the directory is made.
- **`run.toml`:** the scenario, seed, node count, duration and skein-sim's version; what the run ran on, read before
  the testbed is built (ADR-135): the flake revision (`nixos-version --json`'s `configurationRevision`, which
  `nixosConfigurations.simhost` sets), the NixOS version, the kernel's release, batman-adv's version and its
  `fast_repair` (one for every node; none before S5), each in `[provenance.known]` or, with why it could not be read,
  in `[provenance.unknown]`; then the run's t = 0 (UTC) with its setup (ADR-223): `[setup]`'s `took_ms`, from the
  medium's start until the testbed was up, and `[setup.boot_ms]`, each node's container from the start of the boots
  until its start job ended, which the container template's 1-minute start timeout bounds; and how it ended: `elapsed`,
  `stopped` with its time (`stopped_s`, from t = 0), or the failure's kind.
- **`flows/<name>.csv`:** what each flow measured, times in seconds from t = 0 to the microsecond.
  - Datagram flows (`probe`, UDP `bulk`, `cot`, `geochat`, `ptt`, `broadcast`):
    `t_s,event,sender,receiver,seq,bytes,sent_s`, a row per datagram `sent` and per receiver that `received` it, so
    gaps, losses and one-way delays follow exactly (every namespace shares one clock). `seq` counts a sender's
    datagrams in the flow; a datagram sent to a group or to the broadcast address names no receiver (ADR-121,
    ADR-140). A receiver leaves out, with no row, a datagram on its own socket that is not its flow's, one of its
    flow's longer than any flow sends (1472 B) and one of its flow's from none of its senders: each is counted by
    kind and logged once a minute. Other flows' datagrams at a group or the broadcast address, which every flow to it
    shares, and what a packet socket's filter refuses are not counted.
  - Stream flows (TCP `bulk`): `t_s,event,sender,receiver,bytes,reason`: `connected`, each second's bytes `received`,
    `closed` with its reason.
  - Session flows (`tcp_tls`): `t_s,sender,receiver,session,outcome,started_s,connect_s,handshake_s,ttfb_s,ttlb_s,
    bytes,mss`, a row per session when it ends: `completed` or why not, the times from its start at which it opened,
    finished its handshake and got its response's first and last byte (TTFB and TTLB, RFC 9411), the response's bytes
    and the connection's segment size then (ADR-126).
- **`metrics/*.csv`:** every node's state at t = 0 and each second after, read over netlink in its namespace (ADR-111);
  each row at the time its dump answered, each MAC with its node.
  - `originators.csv`: the best route to each originator: next hop, band, batman's throughput, last seen.
  - `neighbours.csv`: each neighbour batman hears (ELP), with its band, throughput and last seen.
  - `stations.csv`: each mesh station of each band: plink state, signal and its average, expected throughput, tx and
    rx bitrates, inactive time, and the cumulative tx packets, retries, failures and rx packets.
  - `interfaces.csv`: each mesh interface's frequency, width and centre frequency.

  A node off or booting gives no rows; a dump that fails is skipped, counted, and logged once a minute. No survey:
  hwsim's is invented; the channel's busy time comes from the airtime accounting (`channel.csv`).
  - `airtime.csv`: each frame's airtime (ADR-112) each second, per band, transmitting node and category: frames,
    tries, bytes, airtime in µs. A frame's airtime is each try's PPDU (802.11's TXTIME of the frame and its FCS) and,
    if acknowledged, a SIFS and the ACK at the control response rate; medium access is not counted.
    - **From the 802.11 header:** `beacon`, `peering`, `management`, `other` (control frames, data frames without
      data).
    - **From what a data frame carries** (ADR-113), decrypted with its transmitter's keys from mac80211's debugfs:
      `elp`, `elp-probe`, `ogm`, `gossip` (the gossip in the multicast packet type), `gossip-copy` (a unicast copy of
      a gossip packet), `gossip-flood` (each send of a batman-adv broadcast of gossip; ADR-172), `flood` (each send of
      a batman-adv broadcast), `multicast` (the multicast packet type), `multicast-copy` (a unicast copy of a packet
      to a group), `data`, `fragment` (a batman-adv fragment, ADR-134), `batman-other`, `non-batman` and
      `undecrypted`.
  - `channel.csv`: each band each second: frames, busy µs and share, the control traffic's µs and share (REQ-NET-06:
    beacons and peering, ELP and its probes, OGMs, gossip in any envelope, its floods too), the floods' µs and share
    beside it, and the frames not accounted (`missed`).

  wmediumd sends skein-sim a record of each frame once its tries ended (Skein's patches 0006 and 0008): when it started
  on the medium, each rate tried with its tries, whether it was acknowledged, and its first bytes. A frame counts in the
  second it starts in, on its radio's band (a scan on another band's channel too); records wmediumd lost are missed on
  their frequency's band, as it counts them (§2.3); seconds are written 2 s after they end. At the stop skein-sim logs
  the records it received and how often each reason read a radio's keys again or held the read back (ADR-165,
  ADR-169).

  - `memory.csv` (ADR-223): each node's container at t = 0 and each second, from its unit's cgroup
    (`/sys/fs/cgroup/machine.slice/container@skein-<N>.service`), in bytes: `t_s,node,current_bytes,peak_bytes,
    anon_bytes,file_bytes,shmem_bytes,kernel_bytes`, `memory.current`, `memory.peak` and `memory.stat`'s keys. What a
    node costs is `anon + shmem + kernel`; `file − shmem` is page cache, charged to the container that read a store
    page first. A node whose container does not run (no cgroup, or one without a live process: `cgroup.events`'
    `populated 0`) gives no row; one that does not run or cannot be read at t = 0, when every container has booted,
    ends the run.
  - `simhost.csv` (ADR-223): simhost's `MemTotal` and `MemAvailable` (`/proc/meminfo`) at t = 0 and each second, in
    bytes: `t_s,mem_total_bytes,mem_available_bytes`.
- **`events.csv`:** a row per event once done and per jammer's end (ADR-111):
  `t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note`: what it acts on, how late it started, a power
  event's times, the link directions it set; `note` marks a jammer's `end` and a `placeholder`.

- **`report/asserts.csv`** (ADR-127): once the run ended (its duration elapsed, or it was stopped), each threshold of
  each assert: `assert,metric,threshold,value,samples,verdict,reason`, the aggregation of the samples (empty without
  any), how many there were, `pass`, `fail` or `no-data`, and why. A run that failed is not judged. stdout says the
  same. `skein-sim assess <run-dir> [--out DIR] [--scenario FILE]` judges a run again, into `DIR` (the run's
  `report/` by default, which must not hold anything): by its scenario's asserts, or by another scenario's whose
  nodes and flows (names and kinds, in order) are the run's.

- **`report/report.md`** (ADR-135), beside `asserts.csv`, which stdout names after it: how many asserts held, the run
  and what it ran on (from `run.toml`), each threshold's verdict, the events as played, then each assert with its
  reasons and its plot, `report/plots/<assert>.svg` (plotters):
  - a trend over the run's time, each sample at its time (a datagram's sending, a silence's start, an event's start,
    a second's start, a session's start, a dump's time): up to 1000 samples as points, more as 500 equal time buckets,
    each its smallest-to-largest band and median, the median's line broken where buckets have no samples; an infinite
    sample marked at the top edge;
  - a rate: its share of yes in each of 500 equal time buckets;
  - one sample per node or route (`formation_s`, `route_changes_per_min`): their empirical distribution;
  - each threshold but `count`'s as a dashed line at its bound; on a time axis every event, bold those the assert
    follows.

- **A comparison's report** (ADR-173): `skein-sim compare <file> <run-dir>… [--out DIR]` puts each run in its variant
  and refuses one that failed or has not ended, one of no variant, one whose nodes, flows or duration (ADR-202) are
  not its variant's run's at its size, and a second run of a variant with one seed. Into `DIR`, by default
  `/var/lib/skein-sim/comparisons/<name>/<UTC time to the millisecond>/`, which must not hold anything:
  - `compare.csv`: each threshold of each comparison against each baseline, then each statistic no threshold bounds:
    `compare,metric,aggregation,variant,baseline,statistic,pairs,estimate,low,high,method,threshold,verdict,reason`,
    `method` `t` or `every-pair`, `verdict` `pass`, `fail`, `inconclusive`, `no-data` or `reported`;
  - `report.md`: how many comparisons held, the variants, each run with how many of its own asserts held (shown,
    not judged), what the runs ran on (a fact that differs between them marked), each row's verdict, then each
    comparison with its reasons, its pairs by seed and the runs without a partner, and its plot,
    `plots/<compare>.svg`: each run's value by variant with each seed's runs joined, and each pair's statistic with
    the estimate, its interval and the thresholds' bounds.

`skein-sim` exits 0 if every assert or comparison held (or there are none), 1 if one did not (a comparison that is
inconclusive or has no data included), 2 if the command failed.

## 3. Test catalog

Levels: Unit, CI (Nix evaluation), VM (NixOS VM test), Sim, WPR (x86 RF bench), Bench (conducted rig, 6 kits), OTA, Field.

| ID | Name | Levels | Metric | Pass criterion (initial) |
|---|---|---|---|---|
| T1 | Mesh formation | Sim, WPR, Bench | time until every node has all originators | ≤ 30 s (50 nodes), excluding the 60 s DFS CAC on `mesh5` |
| T2 | Multi-hop throughput | Sim, WPR, Bench | TCP/UDP throughput vs hops: `mesh24` only, `mesh5` only, dual band (2.4 + 5 GHz) | dual band ≥ 1.5× the better single band at ≥ 3 hops |
| T3 | Reroute | Sim, WPR, Bench | gap in a 50 pkt/s probe flow after dead link, degraded link, node crash; `fast_repair` 1 vs 0 | with fast-repair (Part A): dead link p95 ≤ 1.5 s on dual-band paths (REQ-NET-07, AT-v1 step 10); degraded link switches at the next OGM from a better neighbour; gain vs stock reported. If p95 > 1.5 s: lower `elp_interval` on `mesh5`, then `orig_interval` 500 ms (re-check T11) |
| T4 | Partition / merge / DHCP isolation | VM, Sim | DHCP offers crossing the mesh (incl. with batman gw clients); IP conflicts | zero |
| T5 | PTT | Sim, Bench | mouth-to-ear latency, key-up to TX, TG isolation, floor control + collision lock, late join, dual-watch mix | REQ-PTT-05/07/08; key-up to TX ≤ 100 ms |
| T6 | Video rendition selection | Sim, Bench | fixed ladder (HQ 3 Mb/s, LQ 640×360 @ 15 fps 0.5 Mb/s); per-viewer HQ/LQ choice of each viewer node vs batman path throughput to the source under fades; switch points; stalls | HQ only while path throughput ≥ 1.5 × HQ bitrate for 10 s, else LQ; switches at keyframes; no stall > 2 s; LQ always flows |
| T7 | Multicast scaling | Sim, WPR | delivery ratio of CoT from 50 nodes + 2 active TGs + gossip; envelope per traffic class (`multicast`, `multicast-copy` and `flood` frames per node, ADR-134; gossip's `gossip`, `gossip-copy` and `gossip-flood`, ADR-172); packet sizes; every originator announcing the multicast packet type | ≥ 99 %; CoT and gossip ≤ 900 B; Skein-generated CoT, voice, gossip and video (4 × 188 B datagrams) only in the multicast packet type (no unicast copies, no floods, ADR-171); EUD packets too large for it (CoT > 932 B at 50 nodes) as unicast copies to ≤ 16 subscriber nodes, flooded above, counted; within control/QoS budgets |
| T8 | Profile invariants | CI | Nix assertions reject every invalid profile and default (all A-checks with a build part, `nix/tests/regulatory`); the runtime validator applies the same rules where both check a value (A6 and A16 on Nix defaults vs `node.toml`, mounting rules); the shipped `profiles.json` parses in Rust (fixture kept equal to the Nix output) (ADR-076) | 100 % |
| T9 | ATAK Vx interop | WPR, Bench | audio both ways between Vx and pttd/Mumble; bench capture of Vx (V-PTT-1) | intelligible both ways; receiver tolerant (PT ignored, Opus TOC read at 48 kHz) |
| T10 | Boot to mesh-up | Bench | seconds from power to first batman neighbour (`mesh24`); `mesh5` up after CAC reported separately | measured (v2 target < 20 s, excluding the 60 s CAC) |
| T11 | Control overhead | Sim, WPR, Bench | airtime share per band of beacons, ELP (broadcast + unicast probes), OGMs, peering frames, gossip in any envelope (its floods too, ADR-172); beside it, the 3× rebroadcast of other flooded frames (ADR-113); vs N and K | ≤ 10 % per band at typical density (K ≤ 8 in mutual range); ≤ 20 % in the dense case (K = 20, N = 50) (REQ-NET-06). Dense-case estimate is 22–32 %; if confirmed, levers: adaptive ELP 2–3 s, `beacon_int` 1000 TU, `max_peer_links` 8 |
| T12 | Failover matrix | Sim, WPR, Bench | reroute time p50/p95, route flaps, loops for {stock, fast-repair, fast-repair + linkd} × {dead link, degraded link, node crash} | fast-repair dead-link p95 ≤ 1.5 s (REQ-NET-07) and beats stock; no routing loops (in the simulator: none that two once-a-second snapshots in a row show, ADR-205) |
| T13 | QoS under saturation | VM, Sim, WPR, Bench | voice latency/jitter with video + bulk saturating; UP/WMM AC per hop from captures; EUD DSCP rewrite | voice ≤ 400 ms; voice (CS6) in AC_VO on every hop; SA (AF41) → AC_VI, video (CS3) → AC_BE, bulk (CS1) → AC_BK (V-NET-6); AC of batman control frames on air recorded (V-NET-13) |
| T14 | — | — | — | **Removed in Rev 2** (was: EU HaLow duty cycle; HaLow dropped, ADR-037). ID not reused. |
| T15 | Gray-zone stability | Sim, WPR, Bench | route changes/min with a marginal link | ≤ 2/min with linkd |
| T16 | Gossip convergence | Sim | time until all dashboards show all nodes | ≤ 2 gossip intervals |
| T17 | EUD link | VM (service IP, CoT TCP), WPR (USB-C Ethernet adapters), Bench (USB-C gadget) | gadget NCM (configuration 1) + ECM fallback, self-powered, host MAC from the 24AA02E48 (Android names the link `eth*`; iOS on our gadget, V-EUD-1); DHCP without options 3/6 (option 3 only with the toggle); ping ≥ 3 hops; Android (mobile data off) ATAK SA multicast; iTAK SA + GeoChat via CoT TCP `10.73.255.254:8087` (no echo to the sender); service IP never seen on `bat0`; radio marker suppressed while attached; NMEA GGA+RMC ≥ 1 Hz on UDP 4349 used by ATAK Network GPS | works |
| T18 | Update + rollback | VM, WPR, Bench | install via USB-C (Ethernet on x86-bench); forced bad image rolls back | both pass |
| T19 | Mumble bridge | Sim, Bench | audio Mumble ↔ multicast TG both ways; clients on `10.73.255.254:64738`: iPhone "Mumble (new)" (iOS 18+), Android Mumla (best-effort, mobile data off) | works, ≤ +60 ms added latency |
| T20 | Time sync without GNSS | Sim (peering only, §2.1), Bench | chrony offset between nodes | ≤ 10 ms |
| T21 | Container isolation | Sim, Bench | voice latency while a container saturates CPU and network (bridged podman network, CS1 by container subnet) | unchanged within 10 % |
| T22 | Multicast without EUD IGMP | Sim, WPR, Bench | EUD never sends IGMP; static bridge mdb entries on `usb0` (SA, GeoChat, primary + secondary TG); batman multicast requests per node | SA, GeoChat and primary/secondary TG voice reach the EUD; other TGs only after an EUD join; video only to nodes whose EUD opened the RTSP URL (the node joins); nodes without an RTSP viewer receive no video (V-NET-11) |
| T23 | Gateway selection + failover | VM, Sim, Bench | two gateways; active uplink pulled (carrier) and made unreachable (ping targets fail); default route and DNS follow; EUD default-route toggle | uplink health: withdrawal after 3 failed checks (5 s interval), restore after 3 successes; failover ≤ 30 s (REQ-NET-13); toggle off → no DHCP options 3/6, on → option 3 only, EUD internet via gateway |
| T24 | Radar on the 5 GHz mesh | Sim (hwsim `dfs_simulate_radar`, `channels=1`), WPR, Bench (driver debugfs via the quirk module) | `mesh5` pair of every `ground` node after a radar event | channel vacated ≤ 10 s; the whole mesh moves to the next pair of the hashed sequence, no scatter; `mesh24` keeps traffic flowing; all pairs blocked → `mesh5` down + dashboard alarm; return to the first pair after the 30-min non-occupancy |
| T25 | End-to-end MTU/MSS | Sim, WPR, Bench | TCP + TLS at MTU 1500 across ≥ 3 hops and through a gateway | sessions complete; no batman fragmentation; no PMTU black hole (V-NET-3) |
| T26 | Power-pull torture | WPR, Bench | ≥ 50 power cuts | every cycle: boots, config intact, rejoins the mesh |
| T27 | Watchdog recovery | VM, WPR, Bench | hung daemon; restart loop; radio firmware crash/hang; kernel hang | service recovered ≤ 15 s (`WatchdogSec=10s`; 5 restarts in 60 s → reboot); radio recovered by a driver reload through the card's quirk module ≤ 60 s, `mesh5` ≤ 60 s plus its CAC (ADR-194; max 3 per 10 min, then reboot); kernel hang → hardware reset ≤ 60 s (`RuntimeWatchdogSec=30s`); node rejoins |
| T28 | Mounting/regulatory enforcement | Unit, CI, VM, WPR, Bench | invalid channel/power/antenna data; mounting unset / `ground` / `uas`; applied TX power vs formula; pair selection over many mesh IDs | 100 % of invalid profile data rejected at build time and of invalid node settings at runtime (Nix defaults also at build), only the affected band goes down; unset → `mesh24` only + banner; `uas` → `mesh5` off; `ground` → pair ∈ {100+104, 108+112, 132+136}, never weather-radar pairs; `feed_loss_db` > 3 clamped to 3 dB (ADR-060, ADR-072); hash selection near-uniform over the allowed pairs (assumption A-REG-2); applied power = formula (whole dBm, rounded down; ceiling below 0 dBm → band down, A16, ADR-080), configured value = total across chains (RF power sensor on bench); A11 accepts the stock IT regdb (2000 / 2698 mBm ≥ the encoded 100 / 500 mW, ADR-083) and rejects a stricter one |
| T29 | Video selection logic | Unit, Sim, Bench | fade, viewer join (RTSP open), viewer leave, two sources, two viewers on different paths | decisions follow 07 §7.2 (decision vectors + reason strings): HQ only at ≥ 1.5 × HQ bitrate for 10 s, hysteresis, switch at keyframes; each viewer node decides independently; group left when the last RTSP session closes; per-node video egress ≤ 5 Mb/s; no stall > 2 s; LQ flows |
| T30 | Gossip HMAC | VM, Sim | spoofed, unsigned and wrong-key gossip packets | 100 % rejected; valid packets accepted |
| T31 | EUD node-local services | VM (service IP), WPR, Bench | Android with mobile data off reaches RTSP video, dashboard and Mumla at `10.73.255.254` over USB (V-EUD-5); iTAK CoT TCP streaming to `10.73.255.254:8087` over USB: PLI and GeoChat both ways, own CoT not echoed (V-EUD-6); same phone settings work on every node | works on Android and iPhone |
| T32 | Video playback on EUDs | WPR, Bench | ATAK and iTAK open the single "auto" entry (camera marker `__video` = `rtsp://10.73.255.254:8554/skein-<S>`); HQ↔LQ switch at keyframes while a path is faded (V-VID-2, V-VID-3, V-VID-6) | plays on both apps; switches without stall > 2 s |
| T33 | Forced HE40 on 2.4 GHz | WPR | `mesh24` with patch 301 (no 20/40 coexistence fallback) with neighbouring 2.4 GHz networks present: width kept, mesh behaviour, effect on the neighbouring networks (V-NET-14) | HE40 kept ≥ 24 h with ≥ 3 neighbouring 2.4 GHz networks present; `mesh24` peer losses within T15 limits; effect on neighbours measured and recorded (ADR-070 D7) |
| T34 | NATO 6-pin audio adapter | Bench | PRC-152 6-pin accessory-power pin (E vs F), voltage and current (V-HW-10); adapter: dynamic-mic preamp, earphone drive, PTT pin C → CM108 GPIO, U-174 wiring jumpers, accessory power switched from the dashboard; TP-120 with U-94/A and with a powered Constant Able NATO in-line PTT | clean audio loop with both in-line PTTs; PTT detected; accessory power on the verified pin only when enabled |
| T35 | IPv4-only mesh | VM, Sim | IPv6 frames on `bat0`, `mesh24` and `mesh5` while EUDs send IPv6 (router solicitations, MLD, neighbour discovery, mDNS and LLMNR over IPv6, DHCPv6); IPv6 addresses on the node's mesh and EUD interfaces; a router advertisement or DHCP option 108 on the EUD link; `non-batman` frames in the simulator's airtime (ADR-180) | zero |

## 4. NixOS VM tests in CI (small-N)

hwsim radios exist only inside one kernel, so each test boots one QEMU VM running a small simhost (3–5 containers).
A test reads a guest file that can grow (a CSV, a log, a capture) or a long command output through the test driver's
shared directory, checked by SHA-256 (`nix/tests/vm/lib/guest_files.py`), never from the output of the driver's `succeed`,
which QEMU's virtconsole can cut short without an error; a value of one line stays on `succeed`. This holds until the
test driver stops losing output (ADR-166, #617).

| Test | Checks | Tests |
|---|---|---|
| `mesh-3` | skein-sim runs 3 nodes; formation on both bands (`mesh5` after its CAC on the mesh's first pair), each band a mesh point on its own radio in `bat0` with `mesh24` first, `br0` with the 04 §9 address; `mesh_nolearn=1` after the join; nodes 150 m apart in line, whose links skein-sim sets from the budget, so the ends hear only the middle: a two-hop path and EUD to EUD ping between the addresses skein-sim gives the EUDs (ADR-110); the run's metrics give node 1's best route to node 7 through node 4, every node sampled each second, and each interface's frequency, width and centre as `iw` gives them (ADR-111); a node that reboots joins again (S2.03, by the static mesh of ADR-100; by radiod from S3.04, with `fast_repair=1` from S5); no node sends IPv6: each interface of its own (`mesh24`, `mesh5`, `bat0`, `br0`, `usb0`) has IPv6 disabled, no IPv6 address and no IPv6 packet tried since it was created (`Ip6OutRequests`), so IPv6 was off before it came up, also after a reboot (S2.24, ADR-180) | T1 (small), T35 (partly) |
| `sim-links` | skein-sim sets every link before the boot, with each radio's `card_max` read over nl80211 (20 dBm on `mesh24`, 26 on `mesh5` under IT); a station's signal is the budget's SNR − 91 dBm on both bands; a node that drives out of range and back loses its link within `mesh_max_inactivity` and gets it again; once `mesh5` runs, no copy of a frame that hwsim refuses, so none to the `uas` node's `mesh5`, which is down (S2.08, ADR-105, ADR-130) | — (the simulator) |
| `sim-events` | skein-sim plays a 2-node scenario's events, each at its time and logged: a degradation lowers both directions by its attenuation and a jammer only the links into its node (station signals as `check --links --at` gives them); an EUD unplugged and plugged in (the node's EUD port loses and gets its carrier); the uplink placeholders; a cut stops ping, its restore brings it back; radar after the CAC is detected by the node's wpa_supplicant, and not by its neighbour, whose wiphy keeps the channel available; the run's `events.csv` holds each event as played and the jammer's end, and its metrics hold the stations' signals as the budget gives them through the degradation and the jammer, the peer unheard through the cut and heard again after it, and the radar's node on another channel; a gray link stops ping and raises the sender's `tx_failed` while both stations stay peers, batman-adv keeps hearing and routing to the peer and the peer's EUD's broadcasts arrive, and its restore brings ping back (S2.14f, ADR-204); stopped, the run judges its asserts: the radar's Channel Move Time within 10 s, both nodes on the pair before it, `mesh5` on its channel, one peer each, and one built to fail, so skein-sim exits 1, each value as the test works it out from the files (S2.09a, S2.11, S2.13d, S2.14f, ADR-107, ADR-109, ADR-111, ADR-134, ADR-204) | — (the simulator) |
| `sim-power` | skein-sim plays a 3-node scenario's power events, each logged with when its node went off and came on the air: a crash kills the container's processes at once and it stays down; a power-off leaves no radio and no interface but the loopback and the EUD port, down, so the EUD loses its carrier; a `node_down` is a clean stop; a `node_up` makes new wiphys and its neighbours reach the node again; a reboot is a new instance; a node on again joins on `mesh5` only after a CAC of its own, and its neighbours reach it again; `events.csv` gives each power event the times its log line gives, and a node off gives no metrics; `memory.csv` holds every node's container from t = 0, read from its cgroup, and none of a node's while its container is stopped, `simhost.csv` simhost's memory each second, and `run.toml` the setup's time and each boot as the `testbed up` line gives them (S2.15a, ADR-223); no mesh interface leaves its channel or stops beaconing while its node is on the air, also listed in the dump of a wait that times out (#388) (S2.09b, S2.11, ADR-108, ADR-109, ADR-111, ADR-160) | — (the simulator) |
| `sim-traffic` | skein-sim runs a 2-node scenario's flows between the EUDs, each at 10.73.N.100/16, and writes the run's directory: the scenario, its record and a file per measured flow; a probe sends 50 datagrams a second, each with a row, and a link cut shows as a gap of at least the cut in its arrivals; TCP bulk connects, carries bytes each second and closes with its window; UDP bulk sends its rate in its datagrams, most received while TCP fills the link the other way; each node's `mesh24` beacons once each 200 TU while TCP fills the link (#287, ADR-174); nothing is lost before the medium: wmediumd's socket drops no message and hwsim hands it every frame (`d_tx_failed`, ADR-129); each EUD announces itself, its node's translation table holds it before the flows, and ARP drops nothing unresolved (ADR-132); the run's loss counters and each flow's losses by second are logged (#381), and hwsim frees no frame waiting for its tx status and refuses no tx status (ADR-139); a video flow is a placeholder until A3 (S2.10a, ADR-110); the run ends by itself and judges its asserts into its report, each value as the test works it out from the files (delivered, delay percentiles, the reroute after the cut, the longest gap, the longest delay of the datagrams sent from the restore on, which no backlog of the cut holds: ADR-136), one built to fail making skein-sim exit 1; `report.md` says each verdict of `asserts.csv` and what the run ran on, as simhost says it itself (NixOS, kernel, batman-adv; no revision in a VM test, no `fast_repair` before S5), with a well-formed SVG plot of each assert drawn as its samples ask (S2.13b, ADR-135); `skein-sim assess` judges the run again, as it did into the same report, and by another scenario's asserts (S2.13a, ADR-127) | T3 (probe gaps) |
| `sim-routes` | skein-sim judges a run's routing asserts by its nodes' best routes and its events: three nodes in a triangle, 100 m apart, each with a table of both others within seconds; the cut of the strongest link, restored and cut again, makes every route over it switch through the third node; no next hops in a loop that two snapshots in a row show, every looped snapshot logged (ADR-205); the crash of that node while the link is cut leaves those routes nowhere to go, the assert built to fail, so skein-sim exits 1; each value as the test works it out from `originators.csv` and `events.csv` (S2.13c, ADR-133, ADR-205) | T1, T3, T12, T15 (the metrics) |
| `sim-tls` | skein-sim runs TLS sessions both ways between the EUDs of nodes 1 and 7, which are no peers, across node 4: every session completes in its period at a segment size of 1448 B; on the air at node 4, inside batman-adv's unicast packets, every server's handshake flight and response cross in full 1500-B packets, and each ClientHello, with its X25519MLKEM768 share, in one of over 1400 B; no larger packet, no ICMP "fragmentation needed", no batman-adv fragment on any node; every client port even, taken at `connect()` unbound as a phone's app does (ADR-167); EUD 7 has four ports, so the sessions from it reuse them, each still told apart on the air by its SYN (#403); its asserts hold: every session completes, and no fragment is sent on the air (`frames` of `fragment`) (S2.10c, S2.13d, ADR-126, ADR-134) | T25 (two hops, no gateway) |
| `sim-multicast` | skein-sim runs SA and chat between the EUDs of 3 nodes in a line, whose outer two are no peers, and PTT between the nodes: each EUD's reports at its own phase, nearly all received by every other EUD, the `igmp = false` one included, which sends no IGMP; PTT's talkers take turns, nearly every frame received by every other node; at the middle node, RTP and RTCP from the talkers' nodes marked CS6, payload type 111, one SSRC per talker, sequence numbers and 48-kHz timestamps that advance together, the marker only on a talkspurt's first packet, and reports naming the talker (S2.10b, ADR-121); every EUD's broadcasts to 10.73.255.255, each received once by every other EUD, the outer two across the middle node, whatever their IGMP, a `delivered` assert of `rate == 1` held; on the air each a flood of 3 sends a band at its sender and at the middle node, which the outer nodes send again on one band (S2.27, ADR-140); after them, an outer node's datagrams to a talkgroup, whose destinations are the other two nodes, as every node wants all IPv4 multicast without a querier: short ones in the multicast packet type, one frame from the sender per next hop, the destinations split between them, and one from the middle node on to the far one, each next hop that of the default table; 1212-B ones in it too, 1213-B ones as unicast copies, 2 from the sender and 1 on from the middle node; the far node's `mesh24` at 1279 B, below `IPV6_MIN_MTU`, turns the packet type off at the sender until it is back at 1560 B; `bat0`'s `mcast_*` counters grow with the packet type, and the airtime's `multicast` and `multicast-copy` frames hold at least those captured; the bands each relay takes logged, beside a probe's between the outer EUDs (S2.25, ADR-171) | T22 (partly) |
| `sim-airtime` | skein-sim accounts two nodes' frames from wmediumd's records into `airtime.csv` and `channel.csv`, each data frame decrypted with its transmitter's keys: idle, per node and band, beacons once each 200 TU (each TBTT once: #287, ADR-174), ELP, its 262-byte probes and OGMs as the node's intervals give them, each beacon's and ELP's airtime at the multicast rate (24 Mb/s) worked out by hand; each broadcast ping flooded 3 times on each band by its originator alone; datagrams to the gossip's group and port by their envelope, short ones as `gossip` (the multicast packet type), long ones as `gossip-copy`, and those node 1 floods (`multicast_forceflood`) as `gossip-flood`, 3 sends of each on each band, each one's airtime worked out by hand; to a talkgroup in the multicast packet type (`multicast`), which batman-adv takes whenever it fits (ADR-171), or as unicast copies (`multicast-copy`) when too long for it; a probe flow as data; each band's busy, control and flood time the sum of its rows' airtime, exact; nothing undecrypted or missed, no TXTIME other than wmediumd's; once both bands run, no copy of a frame that hwsim refuses, so none across bands; no `non-batman` frame in the whole run, as the nodes send no IPv6, and a `frames` assert of it held (S2.12a, S2.12b, S2.13d, S2.24, S2.26; ADR-112, ADR-113, ADR-125, ADR-134, ADR-172, ADR-180) | T11 (partly), T35 (partly) |
| `dhcp-isolation` | DHCP and DHCPv6 never cross `bat0`, also with a batman gw client | T4 |
| `ipv4-only` | EUDs with IPv6 on send a router solicitation, an MLD report, mDNS to ff02::fb, LLMNR to ff02::1:3, an unsolicited neighbour advertisement to ff02::1, a DHCPv6 Solicit and IPv6 unicast to another EUD's link-local address, with one node a batman gw client and another a server: no IPv6 frame on any node's `bat0`, `mesh24` or `mesh5`, and none reaches another EUD; a VLAN-tagged frame from an EUD does not cross; the nodes' mesh and EUD interfaces hold no IPv6 address (S3.09, ADR-180) | T35 |
| `ptt-loop` | synthetic audio across 3 nodes through the GStreamer pipeline; floor control | T5 (logic) |
| `profiles` | Nix assertions on profile data and defaults, runtime validator of node settings, mounting rules (unset / `ground` / `uas`), allowed 5 GHz pairs and hashed selection, TX power formula, `feed_loss_db` cap (evaluation + unit, no VM needed) | T8, T28 |
| `update-ab` | sysupdate with a fake second image; forced rollback | T18 |
| `gossip-3` | convergence; HMAC rejects spoofed/unsigned/wrong-key packets | T16, T30 |
| `qos-dscp` | DSCP at sources, EUD DSCP rewrite, UP per hop in the hwsim monitor capture | T13 |
| `gateway-2` | two gateways + client: selection, uplink pulled / unreachable → withdrawal, default route and DNS follow | T23 |
| `eud-services` | service IP `10.73.255.254` on every node, ARP/IP for it never on `bat0`; EUD namespace reaches its own node's RTSP, CoT TCP :8087, NTP, dashboard, Mumble; CoT TCP ↔ SA/GeoChat bridging without echo; DHCP without options 3/6 (option 3 with the toggle) | T17, T31 |
| `kernel` | the VM boots `linux-skein` and its running configuration meets the fragments (ADR-082); Skein's cfg80211 from `updates/` (ADR-109); `mac80211_hwsim` radios, signed regdb, nftables and tc features of 04 §7/§11, bridge snooping + mdb, netns/veth, erofs on dm-verity, NCM + ECM gadget on `dummy_hcd`, i6300ESB watchdog, PPS | T8 (kernel part), T28 (regdb) |
| `wpa-supplicant` | Skein's wpa_supplicant is the pinned 2.12.2; two nodes (network namespaces, hwsim `channels=1`, signed regdb, country IT) with the 04 §4.1 settings: `mesh5` completes the 60-s CAC on 100+104 and peers over SAE at 40 MHz; `mesh24` keeps HE40 on 1+5 next to a 2.4 GHz network on channel 3 (`noscan=1`); broadcast data goes out at `mcast_rate` 24 Mb/s; `fixed_freq=1` keeps primary 36 next to an access point on 40 (ADR-084); a radar on one node's `mesh5` makes the channel unavailable on that node's other radio, not on the other node's (ADR-109); PMF: no key refused, each node holds its own IGTK and its peer's at key index 4, and the peer verifies the channel switch announcement the sender broadcasts when it moves its `mesh24`, by the sender's IGTK (ADR-131); a netlink socket released in one node's namespace with the port IDs of the other node's `mesh24` supplicant leaves that mesh as it was (ADR-160) | T1 (link part), T33 (width part) |
| `simhost` | the machine the simulator runs on (ADR-090): it boots `linux-skein` with the pinned batman-adv, Skein's cfg80211 and the patched hwsim from `updates/`; hwsim makes the radios `skein.simhost.radios` asks for, with `channels=1`; country IT from the stock regdb; the wmediumd unit doesn't start at boot or without a configuration, runs the one written for it, takes over the medium with a root-only socket, removes the socket on stop and is never restarted behind skein-sim's back; a NixOS container starts from a system path in a network namespace of its own | — (the simulator's host) |
| `wmediumd` | the pinned Mininet-WiFi fork with Skein's patches (`wmediumd -V`, `-s` in `-h`) is the medium of hwsim radios (`channels=1`), with seven stations (04 §9 MACs) in each mode; two nodes in network namespaces peer through it in an HT mesh on channel 11, a third on channel 6 never does; the wserver socket is root-only; `SNR_UPDATE`, `ERRPROB_UPDATE` and `POSITION_UPDATE` each cut a link and restore it (one run per mode), wmediumd logs the values sent; `SNR_UPDATE` sets both directions, `ONE_WAY_SNR_UPDATE` one (S2.18); no frame crosses a one-way cut, though A sends path replies (unicast management frames) across it (#205); a gray link loses every try of A's unicast data frames to B, none acknowledged, while B hears A's path replies and broadcast data, and needs no mode (S2.14c, ADR-204); "interface not found" and "wrong mode" replies; the medium never falls back while wmediumd runs; SIGINT removes the socket (§2.3), and a radio busy when it stops still sends on hwsim's own medium (ADR-139); the loaded `mac80211_hwsim` is the patched one (`updates/`, tainted `O`), and in an HT mesh rate control takes the status of every frame under a Block Ack session, through wmediumd and on hwsim's own medium (ADR-088); two nodes with the 04 §4.1 configuration settle at one of the model's two best rates (`tools/wifi-rates-reference`): `mesh24` (HT40) at 40 and 14 dB, `mesh5` (VHT40 on 100+104) at 40 and 35 dB (§2.2, ADR-089); it sends a record of each frame it queues, each beacon's TXTIME the standard's (S2.12a, ADR-112) | — (the simulator's medium) |
| `batman` | the pinned batman-adv loads at boot from `updates/`, shadowing the in-tree module; `batctl -v` shows the pinned release for both; two nodes in network namespaces form a B.A.T.M.A.N. V mesh over veth; DAT, BLA, multicast, fragmentation and bonding settings accepted (04 §5) | T1 (module part) |

Experiments are VM tests too long for CI, `legacyPackages.<system>.experiments` (`nix/flake/experiments.nix`):
CI evaluates them, so they keep building, and a developer runs one by its driver. `sim-reboot` (#278): node 4 of
three in line goes off and comes back, a cycle at a time (a reboot, a crash, a reboot whose CLOSE one neighbour
misses, stalls of its supplicants, SAE's retransmission at once), with the static mesh's debug log; each cycle's
outcome is recorded: whether both neighbours peer with its new instance again on each band. It becomes a test with
#278's fix. `medium-backlog` (#408, #457): four runs cut or degrade a link from 75 s to 85 s under a probe of 50
datagrams a second: `sim-traffic`'s nodes 1 and 4 on both bands; the same on `mesh24` alone; three nodes in mutual
range on `mesh24` alone, the cut on one link, probes on it and on untouched links from the same sender and from
another; and b's nodes with the link degraded by 22 dB, to where most frames are given up while some get through. Each
keeps the run's directory, hwsim's counters of each radio before the cut and at the end, wmediumd's and skein-sim's
journals, and a summary worked out from them:
- each probe's delays by the second it was sent, and those of the datagrams sent from 75 s to 85 s, with how many
  waited as long as the receiver's reorder buffer holds the frames after a lost one;
- the senders' routes, their frames and tries on the medium each second, their frames of the category `other` (BARs
  among them), and the frames they gave up;
- wmediumd's tx status reports hwsim refused, `d_tx_dropped`, and each radio's airtime AQL holds pending for VO and
  BE.

`sim-bcast-restart` (#420, S2.28): which of a rebooted node's broadcasts its neighbours drop, and why. Six runs of nodes
1, 4 and 7 in line on `mesh24` alone, node 7 rebooting and sending probes (`ping -b`, a ping to 224.0.0.1): a quiet
node, a busy one and a second reboot within the 30-s reset protection, with BLA off; three reboots and a quiet node with
BLA as the node sets it; and a quiet `broadcast` flow from node 7's EUD to node 1's across a reboot. It captures node 4's
`mesh24` and the `bat0` of nodes 4 and 1; node 4 re-floods a broadcast only once its window took it, so a number it
heard and never re-flooded was dropped. It keeps, with each run's directory and captures:
- each number of node 7's node 4 heard: what it carried, whether node 4 re-flooded it and nodes 4 and 1 handed it up,
  and what batman's window does with it, replayed from the numbers heard;
- each reboot: node 7's new `bat0`, its first neighbour, the first number heard and the first accepted, node 4's last
  number of the old instance and the first new one, the numbers dropped, node 7's `bat0` `tx_dropped`, and the case the
  window predicts against the one observed.

It becomes a check with the fix #421 (S3.06b) decides.

`sim-chain-k` (S2.14b, ADR-195; it replaces #385's `sim-band-gain`): T2 made with `skein-sim compare` on the library's
chain, `sim/comparisons/chain-k.toml`: `chain-k` (dual band) against `chain-k-mesh24` (`mesh24` alone, `uas`) at
`size` nodes (5 by default, 3 to 9), each with seeds 1–3 (a copy of the file per seed), the variants taking turns. It
keeps each run's directory and journal, each run's median throughput and next hops to the chain's last, and the
comparison's report of the median throughput's ratio against 1.5, whose verdict it records: the emulated throughput
can be bound by simhost's CPU rather than the medium, the medium has no spatial reuse within a band, and T2's report is
S9.03's.

`sim-scale` (S2.15a, ADR-223): the library's `typical` and `dense` at each of `sizes` nodes (5 and 20 by default), one
run after the other, in a simhost of `cores` vCPUs and `memory` MiB (the nightly's runner and budget by default: 4 and
11444, 12 GB in MiB). It keeps each run's directory and journal, and summarises what each run used: the setup and the
slowest boot against the template's minute; each node's `anon + shmem + kernel` and `memory.peak`; the page cache
charged to the containers; simhost's `MemTotal − MemAvailable` before the run, at t = 0 and at its most; the share of
the run some task waited for a CPU (PSI); each container's, wmediumd's and skein-sim's CPU time and memory peak as
systemd logs them; the asserts' verdicts, recorded, not required. For each scenario it gives simhost's memory per node
between two sizes, and what a line through them gives at 50 nodes. S2.15b sets the nightly's simhost size from it, and
S2.15c runs it at 50 nodes.

## 5. x86 RF bench (WPR)

Purpose (ADR-050, ADR-061): validate on real hardware what the simulator cannot model and choose the Wi-Fi card at
WPR.1 (AW7916/MT7916 vs AW7990/MT7990 on the bench; WLE7002E25 on documents only), before the SoM gate G1 (milestone
MR). Results feed the sim link models (path-loss and shadowing placeholders, §2.2) and the SoM port (WP4). After MR the
bench stays as a regression rig. Ranges measured on WPR are published (v1; field ranges in v2).

Setup:
- 3–4 x86 mini PCs with AW7916 and AW7990 cards (options in `06-hardware.md`; slot power and fit V-HW-9 — the AW7990
  draws 8.7 W typical, 13.6 W max, ~4 A at 3.3 V; AW7916 ports per ADR-067: ports 1–2 dual-band, port 3 5/6 GHz RX
  only). Software is driver-agnostic (07 §7.6), so both cards run the same image.
- Same modules and services, `skein.platform = "x86-bench"`, image `skein-<version>-x86-bench-mt7916`.
- Phones: Android (ATAK + Vx + Mumla, mobile data off) and iPhone (iOS 18+; iTAK on the CoT TCP endpoint, "Mumble
  (new)") via RTL8153 USB-C Ethernet adapters with PD pass-through.
- Laptop recorder (`/metrics` every 1 s) and a monitor-mode capture card.
- Over the air at the lowest practical TX power indoors, always within `etsi` limits: all nodes `ground` (one DFS
  5 GHz mesh), one node switched to `uas` for T28; outdoor runs on 12.8 V LiFePO4 + 12 V buck-boost.
- Procedure template §6.2; results in `bench/results/<date>-wpr-<procedure>/`.

| Procedure | Content | Tests / items | Pass (initial) |
|---|---|---|---|
| Vendor documents (WPR.1) | request the signed EU DoC + EN 301 893 (master DFS) + EN 300 328 v2.2.2 test reports from AsiaRF (AW7916, AW7990) and Compex (WLE7002E25); certified antenna-gain limits (AW7916 FCC grant: no 5250–5725 MHz, max 5 dBi) | V-HW-11, N13 | per card: documents received / missing recorded as input to the card decision |
| Card comparison (WPR.1) | AW7916 vs AW7990 on the same nodes: power (idle and TX per band, peak current at 3.3 V), mesh stability on both bands, DFS (CAC, radar injection, whole-mesh move); AW7990 firmware availability | ADR-061, N13, V-HW-9 | measurements archived; card chosen at WPR.1 (with V-HW-11) |
| mt76 soak | 72 h on the chosen card, both bands, SAE, all nodes, mixed traffic (voice, CoT, bulk); count outages, peer drops, firmware timeouts (mt76#690), beaconing stalls (#912), PCIe/ASPM errors (#886, `pcie_aspm=off`), kernel panics, watchdog actions and driver reloads | N1, T27 | no outage > 5 s; ≤ 1 peer drop per hour per link at stable attenuation; 0 kernel panics; 0 unrecovered firmware hangs |
| Real ATAK/iTAK | Android and iPhone on different nodes; PLI (Android via multicast, iTAK via CoT TCP), GeoChat, Vx, Mumble; Android IGMP behaviour; static mdb entries on the EUD port; batman multicast requests per node; node-local services and RTSP video on both phones | T17, T22, T9, T19, T31, T32, V-NET-11, V-EUD-5, V-EUD-6, V-VID-6, R10, R11 | SA, GeoChat and voice arrive both ways; video only to nodes with an RTSP viewer; the "auto" entry plays on both apps |
| Fast-repair on air | dead link (node power-off, antenna removal), degraded link (distance/obstruction), node crash (forced kernel panic); `fast_repair` 0 vs 1, with/without linkd | T3, T12 | REQ-NET-07 (dead link p95 ≤ 1.5 s) with fast-repair |
| DFS on the hashed pair | all nodes `ground`; normal CAC 60 s on the pair from the mesh ID hash (no background/zero-wait DFS for mesh); radar injection via driver debugfs → the whole mesh moves to the next pair of the hashed sequence (wpa_supplicant patches 010/011/012; without them a radar hit can split the mesh); all pairs blocked → `mesh5` down | T24, V-NET-9 | all nodes move together; `mesh24` keeps traffic flowing |
| MTU / TLS | MTU 1560 on `mesh24`/`mesh5`; TCP + TLS at 1500 across hops and through a gateway; fallback 1460 + MSS clamp + DHCP option 26 if needed | T25, V-NET-3 | no fragmentation, no black hole |
| Airtime | on-air capture per band: beacons, ELP, OGM, peering, rebroadcasts, gossip; compare with the sim model | T11 | model deltas documented; T11 budgets (10 % / 20 %) checked |
| Forced HE40 | `mesh24` HE40 with patch 301 among neighbouring 2.4 GHz networks | T33, V-NET-14 | behaviour documented |
| Further checks | coverage class (one value per card) and `mesh_nolearn` applied as configured, peer suppression with SAE (V-NET-8), DSCP per hop (V-NET-6, T13), batman control-frame AC (V-NET-13), applied TX power vs formula with the RF power sensor (T28), mounting enforcement incl. `uas` (T28), watchdog and driver reload (T27), update/rollback (T18), power pull (T26), range per band/antenna (published) | — | per item |

HE ER-SU is dropped from v1 (ADR-063): the former ER-SU trial (WPR.9) is removed; long-range work is later research.

## 6. Conducted bench (2.4 / 5 GHz)

### 6.1 Rig topologies
- `chain-6`, `branch` (A–B–C–D–E + C–F, used by AT-v1), `diamond` (two disjoint paths), `full-6`.
- Separate splitter/attenuator networks per band (2.4 GHz and 5 GHz), ADR-067 (supersedes the ADR-060 split options):
  per node, card ports 1–2 (2.4/5 GHz) each go through a 2.4/5 GHz diplexer into the two attenuator networks (2 per
  node, ~12 diplexers; ≈ 1 dB loss, e.g. Compex SMA-DP class 0.9/1.3 dB or WodaPlug DPX-2G5G); port 3 (5/6 GHz RX
  only, "DFS RX and MRC") connects directly to the 5 GHz network (no longer terminated). Port roles are the AW7916's
  (V-HW-8 closed) (the wiring follows the port map of the card chosen at WPR.1).
- Hobby-grade programmable attenuators (~EUR 150 each, USB, to 6 GHz) on **both** band networks: 10–16 units
  ≈ EUR 1.5–2.5k; verify accuracy and isolation of the cheap units on arrival.
- All rig nodes are `ground` (one DFS 5 GHz mesh), so both bands are wired with the same topology and every link can be
  faded per band (e.g. 5 GHz only for AT-v1 step 10).
- `skein-bench` drives programmable attenuators from the same scenario files (time-scaled per-band fades, link cuts).
- Rig rules: shield boxes, minimum TX power, isolation check per band before every run (incl. the port-3 path into the
  5 GHz network), attenuator accuracy check, thermal monitoring (R19, R20).
  HW-M2/M3 (throughput vs path loss per band and width, sensitivity per MCS) calibrate the sim link models.

### 6.2 Procedure template (each bench test, WPR and conducted)
1. Flash all nodes with the same release image (`skein-<version>-<platform>-mt7916`); record version, `BUILD_INFO.json`,
   profile and mounting per node.
2. Configure topology/attenuation; verify isolation per band (max attenuation → link lost).
3. Start the laptop recorder (scrapes `/metrics` on all nodes every 1 s; captures with monitor-mode cards when needed).
4. Run the scenario; log manual observations with timestamps.
5. Archive: metrics CSV, captures, notes, image version + `BUILD_INFO.json` → `bench/results/<date>-<test>/`; results
   of the release test set are linked from the release notes (07 §5.4).

## 7. OTA bench
Indoor building (NLOS), campus/outdoor with tripods; lowest practical TX power indoors; always within the `etsi`
limits (`ground`: `mesh5` on the hashed DFS pair in 5470–5725 MHz, ≤ 27 dBm EIRP, CAC; `mesh24` ≤ 20 dBm EIRP;
`uas`: `mesh24` only). Ranges are recorded per band, mounting and antenna and published in v1 (ADR-052); field
measurements follow in v2.

## 8. Field tests (M6, v2 hardware; selected tests earlier with eval kits or WPR mini PCs on 12 V packs)

| Test | Setup | Measures |
|---|---|---|
| F1 Walk | 4–6 people (`ground`, handheld/worn), urban + building | coverage, reroute, PTT quality, ranges per band |
| F2 Convoy | 2–3 vehicles, each carrying a portable `ground` node in the cabin, + 1 tripod relay, ≤ 100 km/h (assumption A-REG-1, ADR-068) | link durations, reroute, video continuity, DFS in motion (radar events, channel moves; N2, N12) |
| F3 Elevated relay | tripod on high ground (`ground`, DFS) | range per band/mounting/antenna (published; no hard target, ADR-052) |
| F4 Drone relay | node on a multicopter, `uas` (`mesh24` only; 5470–5725 MHz not permitted for UAS) (local rules) | air-to-ground range on 2.4 GHz, handover |
| F5 `etsi` DFS plan | Italy; `ground` nodes on one hashed DFS pair incl. a portable node in a moving vehicle (assumption A-REG-1) and one `uas` node | CAC after boot (`mesh24` carries the mesh meanwhile), radar events and whole-mesh channel moves, DFS behaviour in motion, `uas` reachability over `mesh24`, ranges per band |

Pre-flight checklist: profile `etsi`; mounting set and matching the physical installation (`ground`; `uas` on
drones), confirmed in the dashboard; in-vehicle `ground` use under assumption A-REG-1 (operator responsibility,
ADR-068); antenna gain and feed loss entered
per band; power within limits; logging laptop running.

## 9. v1 acceptance
The 14-step procedure in `01-scope-requirements.md` §7 (AT-v1) is the exit criterion for M4. Summary:
- Setup: conducted rig (§6), `branch` topology A–B–C–D–E + C–F, card ports 1–2 cabled through diplexers and port 3
  to the 5 GHz network, all nodes `ground` (one DFS 5 GHz channel). A: tripod-style SDI source + gateway 1 (advertised
  100 Mbit/s); B: TP-120 headset via an in-line PTT on the NATO 6-pin adapter; C: relay; D: gateway 2 (advertised
  10 Mbit/s); E: Android (ATAK + Vx + Mumla best-effort), mobile data off; F: iPhone (iOS 18+) with iTAK connected to
  the node-local CoT TCP endpoint `10.73.255.254:8087` and "Mumble (new)".
- Key pass conditions: (1) all 6 nodes in each dashboard within 60 s on `mesh24`, `mesh5` up after CAC (≤ 60 s more);
  (3) PLI — E via multicast, F via CoT TCP; radio markers only for nodes without EUD (A, B, C, D); (5) PTT TG1
  headset ↔ Android (Vx) ↔ iPhone (Mumble), talker ID, latency ≤ 300 ms; (6) dual-watch: E on TG1 + TG2 hears both;
  (7) late join: E switches to TG1 mid-transmission and hears the rest; (8) video — one "auto" entry per source plays
  on ATAK and iTAK via node-local RTSP; fading the C–D 5 GHz path makes viewers beyond C switch to LQ (and back)
  without stalls > 2 s; (10) fade the 5 GHz path C–D (5 GHz attenuator only) → traffic continues on 2.4 GHz, reroute
  p95 ≤ 1.5 s; (11) E selects gateway A (higher advertised bandwidth); pulling A's uplink moves E to D ≤ 30 s;
  (13) radar injection on one node → the whole mesh moves to the next pair of the hashed sequence while `mesh24` keeps
  traffic flowing. Other steps unchanged.
- Plus: one node set to `uas` → `mesh5` off on it, still reachable via `mesh24`.
