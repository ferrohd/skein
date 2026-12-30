# 01 — Scope and Requirements

## 1. Vision

An open, reproducible MANET radio that a small team (or a single engineer) can build, modify and study.
Functionally a "simpler MPU5": self-forming mesh, PTT voice, video, situational awareness for ATAK/iTAK,
battery powered, rugged enough for field trials. Every layer above the radio firmware is open and documented.

## 2. Users and use cases

Primary user: the developer (licensed radio amateur) and later other experimenters/makers.
Learning project; no customers, no certification.

| ID | Use case | Notes |
|---|---|---|
| UC-1 | Foot team (urban/indoor, NLOS) shares positions, chat, PTT voice | `ground` mounting; multipath; range measured and published, no target (REQ-NET-09) |
| UC-2 | Vehicle convoy (< 100 km/h) keeps a mesh with elevated relays | each vehicle carries a portable `ground` node in the cabin (no vehicle class, ADR-055), on the same 5 GHz mesh as all ground nodes; ranges measured and published, no target (REQ-NET-09); radar events in motion may move the mesh channel (N2); DFS master in a moving road vehicle allowed as `ground` by assumption A-REG-1 (N12 accepted) |
| UC-3 | Tripod relay on high ground bridges two groups | static, external power; `ground` mounting (same DFS 5 GHz mesh as all ground nodes) |
| UC-4 | Air-to-ground: a drone-mounted node relays or streams video | `uas` mounting: 2.4 GHz `mesh24` only, `mesh5` off (EU: UAS use not permitted in 5470–5725 MHz; ADR-055); elevation helps; ranges measured and published, no target (REQ-NET-09) |
| UC-5 | A 3G-SDI camera (gimbal, broadcast camera, HDMI→SDI converter) streams to every ATAK/iTAK user who taps it | one "auto" entry per source; the viewer's own node picks HQ or LQ and serves it as node-local RTSP (ADR-064) |
| UC-6 | Researcher runs networking experiments in containers on the radios | resource-capped (bulk class) |
| UC-7 | A node with a wired Internet uplink (Ethernet) acts as gateway for the mesh; another gateway takes over if it fails | v1; EUDs get Internet only where the node's "EUD default route" toggle is on |

## 3. Scope

### 3.1 In scope (by milestone)

| Milestone | Scope |
|---|---|
| **v1** (M4) | ATAK end-to-end on **6 AM67A evaluation kits**: `etsi` profile only (regdomain IT; `mounting` `ground` / `uas`: one DFS 5 GHz mesh for all ground nodes, `uas` = 2.4 GHz only; ADR-055), dual-band mesh on one Wi-Fi card (card chosen at WPR.1, provisional reference AW7916/MT7916; ADR-061) (`mesh24` + `mesh5`, batman-adv with fast-repair patch Part A), latest stable kernel (ADR-062), Internet gateway (2 gateways, failover), PTT (headset on the NATO 6-pin adapter via an in-line PTT + Android Vx (Mumla best-effort) + iPhone "Mumble (new)"), SDI video with a fixed HQ/LQ ladder and per-viewer selection via node-local RTSP (ADR-064), CoT incl. position sharing and a CoT TCP endpoint for iTAK, USB-C EUD link (Android + iPhone iOS 18+) with node-local services on the anycast IP `10.73.255.254` (ADR-065), dashboard, USB-C updates, hardware watchdog, factory reset, power-pull robustness, 50-node simulator, x86 RF bench (WPR; stays as regression rig after MR), conducted (with diplexers, ADR-058) + over-the-air bench |
| **v2** (M5–M6) | Custom carrier board (KiCad; 2 dual-band SMA + 1 SMA for card port 3 + GNSS SMA, Wi-Fi card thermal design, PCIe slot power), handheld + vehicle/tripod enclosures, PRC-148/152 battery (reused community design, ADR-067), 8–28 V input, 6–8 h handheld runtime, USB-PD EUD charging, rotary knobs + status LED, native I2S audio codec behind the NATO 6-pin audio interface, field trials (walking, convoy, relays) |
| **Later** (L*) | RoIP/LMR interop (L1), ATAK plugin (L2), Bluetooth (L3), BLOS mesh-over-IP — batman-adv over WireGuard + VXLAN (L4; the gateway itself is v1), US profiles `fcc` and `ham-us` (L5). Later tasks without a phase number: adaptive video encoder after porting TI's wave5 runtime bitrate/force-key-frame patches (ADR-064); HE ER-SU research (ADR-063) |

### 3.2 Out of scope — permanently

- Custom waveform, SDR, FPGA PHY.
- Anti-jam, frequency hopping, LPI/LPD.
- Certified cryptography (FIPS), key fill, zeroize, tamper detection.
- Android runtime / Android apps on the radio (containers only).
- Regulatory certification (FCC/CE) and EU RED conformity assessment of the device. The EU has no "modular
  approval": whoever puts the final equipment into service is responsible (self-declaration under Annex II
  possible); operators remain responsible (ADR-033, ADR-068). Operation stays within ETSI rules (v1) — and Part 15 /
  amateur rules with the later US profiles — using certified modules where applicable (card certification checked
  via V-HW-11 before the card decision at WPR.1).
- AV1 video.
- Recording of video or voice on the radio.
- A supported on-radio TAK server (anyone may run one in a research container; not supported or tested).
- HaLow / 802.11ah, in any phase (ADR-037, ADR-054).
- OpenMANET compatibility, wire or mesh level; ideas are reused only, application-level ATAK compatibility is kept
  (ADR-051, ADR-054).
- Encrypted overlays (Yggdrasil, cjdns) on the RF links (ADR-054).
- The `ham-it` profile (Italian amateur 5 GHz allocations give no 40 MHz channel; ADR-039).

Unscheduled candidates (not out of scope, not planned): video decode / HDMI output, IPv6 mesh services (v1 is IPv4
only, ADR-180; a dual-stack sketch in 04 §18).

### 3.3 Out of scope — for now (explicit non-goals of v1/v2)

- Authentication/authorisation on management interfaces (lab-only, see REQ-MGT-03; gateways drop all WAN input).
- Persistent logs (volatile only; metrics are scraped live).
- Mission bundles / configuration push over the mesh (per-node dashboard only).
- Over-the-mesh software updates (USB-C only).
- Wi-Fi access point for EUDs (USB-C only).
- Kernel patches to batman-adv or radio drivers beyond the single local fast-repair patch (ADR-038; Part A only,
  ADR-056), which is not upstreamed (L5 `ham-us` may need an mt76 channel patch, ADR-068).
- 6 GHz operation (shares the 5 GHz radio; VLP rules unsuitable; ADR-037).
- 5 GHz on `uas` (drone-mounted) nodes (not permitted in 5470–5725 MHz); a vehicle mounting class (vehicles carry a
  portable `ground` node); 5150–5350 MHz; weather-radar channels 116–128 (assumption A-REG-3) (ADR-055, ADR-068).
- HE ER-SU (extended range): dropped from v1, later research (ADR-063).
- Runtime-adaptive video encoder (mainline wave5 has no runtime bitrate change or forced keyframe): v1 uses a fixed
  ladder; adaptive encoder is a later task (ADR-064).
- Per-node channel or channel-width override (v1; B17, ADR-059).
- Browser PTT, link-gated PTT cues, spoken talkgroup announcements (declined).
- Mil-circular connectors, IP67, MIL-STD testing.

## 4. Constraints

| ID | Constraint |
|---|---|
| C-1 | Solo developer, full-time; skills: embedded Linux/kernel, networking. No in-house RF/PCB/mechanical expertise → modules and reference designs only. |
| C-2 | v1: unlicensed spectrum in the EU only (Italy as reference, regdomain IT only): `etsi` profile, 2.4 GHz ISM on every node and 5 GHz RLAN 5470–5725 MHz with DFS on `ground` nodes (ADR-055). US operation (`fcc` unlicensed, `ham-us` amateur) is a later phase (L5). |
| C-3 | Fully open source: AGPL-3.0 software, CERN-OHL-S-2.0 hardware. Vendor firmware blobs (MediaTek, TI) are redistributable binaries, documented as such (checked at WPR.1: redistribution terms of the Compex-only board.bin/regdb.bin, only if the WLE7002E25 is chosen). |
| C-4 | Budget flexible; no test equipment owned at start. |
| C-5 | Build hosts: x86_64 Linux (64 GB+ RAM, 16+ threads, KVM) and Apple Silicon Mac (aarch64-linux builder). GitHub Actions CI. |
| C-6 | No dates; milestone-driven. |
| C-7 | Regulatory stance (ADR-068): MIMIT is not consulted; the plan relies on the recorded assumptions A-REG-1..4 (§5.7). EU RED conformity assessment is permanently out of scope; operators remain responsible. |

## 5. Requirements

Priority: **M** = must for the milestone, **S** = should, **C** = could. "Verify" column says where it is proven:
Sim = simulator, Bench = x86 RF bench (WPR) or 6-node eval-kit bench (conducted + OTA), Field = outdoor trial,
Insp = inspection/review, CI = automated check in CI. Test IDs (T*) refer to `08-simulation-testing.md`.

### 5.1 Network (NET)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-NET-01 | Nodes form and heal a mesh automatically with no master node; 10–50 nodes per mesh (50 proven in the simulator; v1 proven on 6 nodes). | M | v1 | Sim (50), Bench (6) |
| REQ-NET-02 | The two 802.11s interfaces of the node's single dual-band Wi-Fi card (chosen at WPR.1; provisional reference AW7916/MT7916, ADR-061), `mesh24` (2.4 GHz) and `mesh5` (5 GHz), are joined into one batman-adv mesh; `mesh24` is the primary hard interface (the band every node has, incl. `uas`); routing chooses per destination. The software is driver-agnostic: `skein-radiod`/`skein-linkd` use nl80211/cfg80211 only; driver-specific behaviour lives in per-driver quirk modules (mt7915e, mt7996e, ath12k; ADR-063). | M | v1 | Sim, Bench |
| REQ-NET-03 | The mesh is one flat IPv4 L2 domain (`10.73.0.0/16`, node N = `10.73.N.1`) that carries no IPv6: no IPv6 frame crosses `bat0`, and nodes send none on the mesh or EUD interfaces (ADR-180); each node serves DHCP (`10.73.N.100–199`) only to its locally attached EUD, and neither DHCP nor DHCPv6 crosses `bat0`; nodes never send router advertisements or DHCP option 108 (RFC 8925); the EUD gets a default route only when the node's "EUD default route" toggle is on (default off: no option 3 (router) and no option 6 (DNS), the phone keeps cellular for Internet; on: option 3 only; ADR-065). | M | v1 | Sim (T4, T35), Bench |
| REQ-NET-04 | IP multicast is listener-aware only (batman-adv `multicast_mode` 1, no deliberate flooding; ADR-042, ADR-057): video reaches only nodes with subscribed viewers; ATAK SA, GeoChat, the node's PTT talkgroups and gossip reach every node because its own daemons subscribe; the attached EUD receives ATAK SA (239.2.3.1), GeoChat (224.10.10.1) and the node's primary + secondary talkgroups via permanent bridge mdb entries on `usb0`, independent of EUD IGMP behaviour (verify V-NET-11); video groups are joined by the viewer node's MediaMTX (ADR-064), other talkgroups follow EUD IGMP via snooping. batman-adv sends every packet that fits its multicast packet type in it (ADR-171): video datagrams (4 × 188 B) fit up to 79 subscriber nodes (no flooding); residual flooding only for oversized EUD-originated packets (e.g. CoT > 932 B at 50 nodes), accepted and measured in T7. | M | v1 | Sim (T7, T22), Bench |
| REQ-NET-05 | QoS by DSCP precedence classes mapped to WMM ACs and preserved at every batman-adv hop: voice CS6 (AC_VO) > SA/GeoChat/gossip AF41 (AC_VI) > video CS3 and default CS0 (AC_BE) > bulk CS1 (AC_BK). Voice uses AC_VO on every hop. EUD traffic is re-marked on ingress (phones cannot self-promote). Caps: video 5 Mb/s per node, bulk (containers, updates, EUD Internet) 2 Mb/s per node by default. | M | v1 | Sim (T13), Bench (T13) |
| REQ-NET-06 | Control traffic — 802.11s beacons and peering, ELP (incl. unicast probes), OGM, gossip — uses ≤ 10 % airtime per band at typical density (≤ 8 nodes in mutual range) and ≤ 20 % in the dense case (20 nodes in range, 50 nodes total) (ADR-056). The dense-case estimate is 22–32 % (estimate; ELP probes + beacons dominate) → T11 must confirm; levers: adaptive ELP 2–3 s, `beacon_int` 1000 TU, `max_peer_links` 8. | M | v1 | Sim (T11), Bench |
| REQ-NET-07 | When a used link dies and an alternative exists, traffic on dual-band paths reroutes with p95 ≤ 1.5 s via batman-adv fast repair Part A (ADR-056: a dead neighbour's link throughput is forced to 0 immediately); a degraded (not dead) link is switched at the next OGM from a better neighbour. If p95 > 1.5 s in T3, levers: lower `elp_interval` on `mesh5`, then `orig_interval` 500 ms (re-check T11). | M | v1 | Sim (T3, T12), Bench |
| REQ-NET-08 | Link-layer encryption always on in v1: 802.11s SAE with CCMP-128 and PMF required (`ieee80211w=2`), shared mesh passphrase. | M | v1 | Insp, Bench |
| REQ-NET-09 | Achievable ranges are measured and published per band, mounting and antenna — in v1 on the x86 RF bench (WPR) and the OTA bench, in v2 in the field; there is no hard range target. ACK timeout (distance) is configured per profile (`etsi`: `mesh24` 5000 m, `mesh5` 3000 m); the coverage class applies to both bands of the card, so one value per node = the max of the two (ADR-063). | S | v1 (bench), v2 (field) | Bench, Field |
| REQ-NET-10 | Per-link and per-path telemetry (signal, rate, throughput, loss, channel busy, control airtime, band) available locally and mesh-wide on the dashboard. | M | v1 | Bench |
| REQ-NET-11 | A new node's `mesh24` links are usable within 5 s of radio start; on every `ground` node `mesh5` transmits only after the DFS channel availability check (CAC, 60 s at every boot), and `mesh24` carries the mesh meanwhile; `uas` nodes have no `mesh5`. | S | v1 | Sim, Bench |
| REQ-NET-12 | MTU: `bat0` carries 1500-byte frames without fragmentation (MTU 1560 on `mesh24`/`mesh5`, verify V-NET-3; fallback `bat0`/`br0` 1460 + MSS clamp + DHCP option 26); TCP and TLS at 1500 B are tested end to end across hops. | M | v1 | Sim (T25), Bench (T25) |
| REQ-NET-13 | Gateway: any node can provide an Internet uplink on its Ethernet port (DHCP client, NAT, MSS clamp, WAN input dropped except established/related, no forwarding WAN → mesh); several gateways may be active at once; uplink health = carrier + DHCP lease + ping to 2 configurable targets every 5 s (3 failures → gateway withdrawn, `gw_mode` client; 3 successes → restored); default advertised bandwidth 10/10 Mbit/s (configurable); every node follows batman-adv's selected gateway for its default route and DNS; failover to another gateway ≤ 30 s. | M | v1 | Sim (T23), Bench |
| REQ-NET-14 | Mesh-wide node metadata via `skein-gossipd`: every packet ≤ 900 B and authenticated with a truncated HMAC-SHA256 (16 B; key = HKDF-SHA256 of the mesh passphrase with the mesh ID as salt; wire format B28, ADR-059) (spoofed/unsigned packets rejected); all dashboards converge within ≤ 2 gossip intervals. | M | v1 | Sim (T16, T30) |

### 5.2 Voice / PTT (PTT)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-PTT-01 | 16 talkgroups; each node monitors a primary and a secondary talkgroup simultaneously (dual-watch); transmit on primary. Mix: primary 0 dB, secondary −6 dB, ducked a further −12 dB while primary is active. | M | v1 | Bench |
| REQ-PTT-02 | Wire format: RTP, Opus 48 kHz mono, 20 ms frames, PT 111, 24 kb/s default; one IPv4 multicast group + port per talkgroup (`239.73.16.n : 40000+2n`, RTCP +1), DSCP CS6; marker bit only on the first packet of a talkspurt, continuous timestamps, per-node SSRC, RTCP SR + SDES every 5 s; compatible with the ATAK "Vx" voice plugin in multicast mode (verify, V-PTT-1). | M | v1 | Bench (T9) |
| REQ-PTT-03 | Headsets connect through a NATO 6-pin audio receptacle (panel U-283/U class; accepts U-329/U 6-pin and U-229/U 5-pin plugs, as on AN/PRC-148/152; pinout A ground, B speaker, C PTT to ground, D mic, E/F non-standard). A Nexus TP-120 headset (U-174/U plug: 4 contacts, no PTT; wiring NATO/aviation vs Amphenol vs Peltor, jumper-selectable) works through an in-line PTT (e.g. U-94/A passive, or powered DISCO32 Constant Able NATO). Mic input for low-impedance dynamic mics (5–150 Ω), no DC bias, 40–60 dB low-noise preamp; earphone drive 10 Ω–1 kΩ; 3.3 V current-limited accessory power on the PRC-152 pin (E or F, V-HW-10), switchable in the dashboard. v1: adapter board = CM108-class USB audio + preamp + earphone amp + receptacle, PTT (pin C) → CM108 GPIO (or SoC GPIO); v2: same front end with the native I2S codec (ADR-066). | M | v1 | Bench |
| REQ-PTT-04 | Mumble clients on EUDs join talkgroups (channels TG01–TG16) through their own node's `umurmur` server (node-local service `10.73.255.254:64738`, ADR-065) bridged by `skein-pttd`. iPhone voice in v1 via the App Store app "Mumble (new)" (iOS 18+; backup "Wumble – Mumble", iOS 26.5+). Android voice = ATAK Vx (RTP multicast, REQ-PTT-02); Mumla best-effort (needs mobile data off, REQ-EUD-02). | M | v1 | Bench (T19) |
| REQ-PTT-05 | Late join: a listener who joins or switches talkgroup during a transmission hears the rest of it. | M | v1 | Bench |
| REQ-PTT-06 | Talker ID: the current talker (callsign/node) is shown on the dashboard from the start of the talkspurt (RTCP SDES NAME = callsign sent at talkspurt start). | M | v1 | Bench |
| REQ-PTT-07 | Half-duplex floor control per talkgroup: if a non-local SSRC was heard within 300 ms, local PTT is refused with a busy tone and nothing is transmitted; on collision, nodes lock to the first talker for the talkspurt and ignore other SSRCs until 300 ms of silence. | S | v1 | Bench |
| REQ-PTT-08 | Mouth-to-ear latency ≤ 300 ms across 3 hops on an unloaded mesh, ≤ 400 ms under video load; PTT key-up to TX ≤ 100 ms. | S | v1 | Bench |
| REQ-PTT-09 | Opus in-band FEC is on and **decoded** at the receiver (packet-loss hint adapted 10–30 % from jitter-buffer gap statistics), plus PLC up to 200 ms; DTX off. | M | v1 | Sim, Bench |

### 5.3 Video (VID)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-VID-01 | 3G-SDI input (1080p60/50/30, 720p60) via SDI→MIPI CSI-2 bridge. | M | v1 | Bench |
| REQ-VID-02 | H.264 hardware encoding (AM67A Wave5). No other codecs. | M | v1 | Bench |
| REQ-VID-03 | Delivery across the mesh as UDP MPEG-TS (4 × 188 B = 752 B payload per datagram, so it fits batman-adv's multicast packet type; ADR-057) to one IPv4 multicast group per rendition per source (HQ `239.73.32.N:5600`, LQ `239.73.33.N:5600`), DSCP CS3; the groups are joined by the viewer node's MediaMTX, not by EUD IGMP over USB (ADR-064); only subscriber nodes receive the stream. | M | v1 | Bench |
| REQ-VID-04 | Two renditions per source as a fixed ladder in v1 (ADR-064): HQ per source setting, default 1080p30 @ 3 Mb/s (option 720p60 @ 3 Mb/s); LQ 640×360 @ 15 fps @ 0.5 Mb/s (exact 3:1 from 1080p); GOP 1 s for both. LQ is scaled on the CPU (libyuv NEON: UYVY → I420 + downscale); HQ is encoded zero-copy from UYVY (capture buffers ≥ 3840 × 1088 bytes, 1080 cropped via S_SELECTION). An adaptive encoder is a later task (TI's out-of-tree wave5 runtime bitrate/force-key-frame patches). | M | v1 | Bench |
| REQ-VID-05 | Per-viewer selection via node-local RTSP: every node's MediaMTX serves `rtsp://10.73.255.254:8554/skein-<S>`; when the attached EUD opens it, the node joins source S's HQ group if the batman-adv path throughput to S is ≥ 1.5 × HQ bitrate for 10 s, else LQ, and switches at keyframes with hysteresis. One "auto" ATAK/iTAK video entry per source: camera marker CoT type `b-m-p-s-p-loc` whose `__video` URL is that RTSP URL (valid on every node because the anycast IP is node-local). ATAK and iTAK both play RTSP (iTAK plays only RTSP/RTSPS/RTMPS); V-VID-2, V-VID-3, V-VID-6. | S | v1 | Bench |
| REQ-VID-06 | Per-node video egress is capped (5 Mb/s aggregate, tc police) and marked CS3, below SA in priority. | M | v1 | Bench |
| REQ-VID-07 | Glass-to-glass latency ≤ 500 ms at 3 hops (stretch). | C | v1 | Bench |
| REQ-VID-08 | Capacity is planned for up to 2 simultaneous video sources per mesh. | M | v1 | Sim, Bench |
| REQ-VID-09 | No runtime rate feedback loop in v1 (mainline wave5 reads the bitrate only at STREAMON and has no forced-keyframe control; ADR-064): rate adaptation is the fixed ladder (REQ-VID-04) plus per-viewer HQ/LQ selection (REQ-VID-05). Source-side receiver reports (UDP 5610) and queue-delay probes (UDP 5611) are dropped for v1. The adaptive encoder loop (ADR-045) returns with the later wave5 patch port. | M | v1 | Sim: T29 (T29 reworked as the video selection-logic test, 08); Bench (V-VID-6) |

### 5.4 Situational awareness (SA)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-SA-01 | Each radio publishes itself as CoT (type `a-f-G-U-U-S-R`, uid `SKEIN-<N>`, callsign (`skein-N` if none is set), position, battery when available, link summary) on the ATAK SA multicast group every 10 s or 25 m of movement, in TAK protobuf mesh format by default (per-node switch to XML); CoT TCP clients (iTAK) receive it via the node-local endpoint (REQ-SA-02). The radio marker is **suppressed while an EUD is attached** (one icon per person; unattended relays/vehicles still shown). One camera marker per video source carrying the "auto" RTSP entry (REQ-VID-05; uid (uid `SKEIN-<N>-CAM`, replacing `SKEIN-<N>-CAM-HQ` / `-LQ`; ADR-070), every 30 s and on change, stale 5 min) is always published when the source has a position. | M | v1 | Bench |
| REQ-SA-02 | EUD-originated SA multicast and GeoChat traverse the mesh, also when the EUD never sends IGMP. Every node runs a node-local CoT TCP streaming endpoint at `10.73.255.254:8087` (plain TCP; ADR-065): it bridges mesh SA 239.2.3.1:6969 and GeoChat 224.10.10.1:17012 ↔ TCP clients, republishes a client's own CoT to the mesh multicast groups and never echoes it back to the sender. iTAK always uses this endpoint (configured as a TAK server); Android ATAK uses multicast (static mdb entries on `usb0`) and may also use the endpoint. | M | v1 | Sim (T22), Bench (V-EUD-6) |
| REQ-SA-03 | GNSS L1/L5 receiver provides position and PPS-disciplined time (gpsd + chrony); without GNSS, nodes keep mesh-wide time sync via chrony peering. | M | v1 | Bench |
| REQ-SA-04 | Position sharing: the radio uses its own GNSS first; without a fix it adopts the attached EUD's self-position (CoT from the EUD's IP only; only the EUD's own PLI uid, learned from its first self-report); with a fix it sends NMEA GGA + RMC ≥ 1 Hz with current UTC to an **Android** EUD on UDP 4349 (ATAK Network GPS; per-node toggle, default on). iTAK has no external/network GPS input → iPhones use their own GPS; the radio's position reaches them via radio PLI (ADR-065). The merged position is owned by `skein-cotd` and published to gossip. | M | v1 | Bench |

### 5.5 End-user devices (EUD)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-EUD-01 | One EUD per radio: Android (ATAK) or iPhone with USB-C (iTAK; iOS 18+, required for iPhone voice) connects over USB-C as a USB Ethernet device: CDC-NCM in configuration 1 + CDC-ECM fallback, configuration self-powered (`bmAttributes` 0xC0). The host-side MAC (the MAC the phone sees, configfs `host_addr`) is globally administered (U/L and I/G bits clear) from a Microchip 24AA02E48 EUI-48 EEPROM (I²C breakout on v1 eval kits, on-board on the v2 carrier); device-side MAC `02:73:00:NN:00:0E` (ADR-065). | M | v1 | Bench (V-EUD-1) |
| REQ-EUD-02 | EUD receives a DHCP lease from its own radio (options per REQ-NET-03). Every node serves its EUD node-local services on the anycast service IP `10.73.255.254` (on `br0` of every node; ARP and IP for it dropped on `bat0`, so it never crosses the mesh): RTSP :8554, CoT TCP :8087, NTP :123, dashboard :80, Mumble :64738 — the same addresses on every node (ADR-065). ATAK SA, GeoChat and the node's primary + secondary talkgroups reach the EUD over the USB Ethernet interface independent of the EUD's IGMP behaviour (static mdb entries on `usb0`); other talkgroups need an EUD IGMP join; video is served as node-local RTSP (REQ-VID-05). Android operating procedure: **mobile data off** while using Skein (unicast to node-local services needs it; V-EUD-5). | M | v1 | Bench (V-EUD-5, V-EUD-6) |
| REQ-EUD-03 | The radio charges the EUD via USB-PD (source role while remaining USB device) with a configurable limit (off / trickle / full). | M | v2 | Bench |

### 5.6 Management (MGT)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-MGT-01 | Each node serves a web dashboard (axum + askama + htmx): node status, mesh map/topology, links, talkgroups, video sources, gateway status, warnings (node-ID conflict, profile mismatch, `mounting` unset banner, no 5 GHz DFS channel available); configuration: node ID, callsign, profile (v1: `etsi`), `mounting` `ground` / `uas` (with confirmation), passphrase, talkgroups, per-band antenna gain and feed loss, TX power request, EUD default route toggle, NMEA-to-EUD toggle, audio accessory power (NATO 6-pin, ADR-066), HQ setting per video source (1080p30 / 720p60, ADR-064), timers. No per-node channel/width override in v1 (the `mesh5` pair follows the mesh ID hash, ADR-055). | M | v1 | Bench |
| REQ-MGT-02 | OS updates are installed from a bundle over USB-C (upload in dashboard or CLI); A/B slots with automatic fallback on failed boot. | M | v1 | Bench |
| REQ-MGT-03 | No authentication on dashboard/API in v1/v2 (lab use). SSH is key-only. This must be stated on the dashboard banner. Gateway nodes drop all input from the WAN port (established/related only), so management is never reachable from the uplink. | M | v1 | Insp, Bench |
| REQ-MGT-04 | Logs are volatile. Every service exposes Prometheus metrics; the dashboard serves an aggregated `/metrics` so a laptop can record tests live. | M | v1 | Bench |
| REQ-MGT-05 | User containers (podman) run research workloads with CPU/memory/network caps (bulk class) that cannot starve voice or routing; bridged podman/netavark network by default, CS1 marking by container subnet in the nftables forward hook (ADR-069). | S | v1 | Bench |
| REQ-MGT-06 | Configuration made in the dashboard persists across reboots and updates (`/persist`). | M | v1 | Bench |
| REQ-MGT-07 | Hardware watchdog (systemd `RuntimeWatchdogSec=30s`, `RebootWatchdogSec=10min`; per-service `WatchdogSec=10s`, `StartLimitBurst=5` in 60 s → reboot); on a radio firmware hang `skein-radiod` reloads the Wi-Fi driver via its per-driver quirk module (mt7915e for the AW7916; ADR-063) (max 3 reloads per 10 min, then reboot). The node recovers without manual intervention: service ≤ 15 s, radio ≤ 60 s, kernel hang → hardware reset ≤ 60 s (B2, ADR-059). | M | v1 | Bench (T27) |
| REQ-MGT-08 | Factory reset returns the node to its default configuration: it wipes `/persist` and the containers partition and keeps both root slots. Triggers: dashboard, `skeinctl` (USB-C local access trusted), a "factory reset" boot-menu entry (systemd-boot) on eval kit/x86; v2 also the volume knob pressed at power-on (B3, ADR-059). | M | v1 | Bench |
| REQ-MGT-09 | Power-pull robustness: removing power at any moment leaves system and configuration intact and the node boots back into the mesh (T26: ≥ 50 cycles). | M | v1 | Bench (T26) |

### 5.7 Regulatory (REG)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-REG-01 | v1 supports only the `etsi` profile with regdomain IT only (other EU country codes later) and the stock upstream `wireless-regdb` (ADR-060; no custom regdb in v1). The per-node setting `mounting` = `ground` \| `uas` (default unset, must be chosen; while unset `mesh24` runs, `mesh5` is down and the dashboard shows a banner). All `ground` nodes (handheld, worn, tripod relay, portable node in a vehicle cabin) form one `mesh5` in 5470–5725 MHz, max 27 dBm EIRP (500 mW: 1 W limit − 3 dB, no TPC in Linux/mt76); `uas` (drone-mounted) nodes run `mesh24` only (`mesh5` off: UAS use not permitted in 5470–5725 MHz). `mesh24` (channels 1+5, HE40, ≤ 20 dBm EIRP) runs on every node. Invalid channel/power/mounting combinations are rejected at build time (Nix assertions) and at runtime (`skein-radiod`); a failed runtime validation takes down only the affected band. A portable DFS-master `ground` node in a moving road vehicle is allowed as `ground` (assumption A-REG-1; risk N12 accepted). | M | v1 | CI (T8), Sim (T28), Insp |
| REQ-REG-02 | TX power per band and node: `tx_total_dBm = min(requested, card_max, max_EIRP − antenna_gain_dBi + feed_loss_dB)`; the EIRP limit applies to the total of all chains (confirmed: the configured value is the total across chains, mt76 subtracts the path delta; ADR-063); beamforming off on mesh; antenna gain ≥ 0. Defaults: `antenna_gain_dbi` 5 dBi (bundled antennas, verify; AW7916 max certified antenna gain 5 dBi dipole), `feed_loss_db` 0, capped at 3 dB. | M | v1 | Insp, Bench (T28) |
| REQ-REG-03 | DFS on `mesh5` of every `ground` node (ADR-055): the 40 MHz pair is chosen per mesh, uniformly and deterministically from a hash of the mesh ID, among 100+104, 108+112 and 132+136 (EU: equal selection probability for all available channels; hash-per-mesh compliance = assumption A-REG-2). Every node is a DFS master: 60 s CAC at boot before `mesh5` transmits (normal CAC; no background/zero-wait DFS for mesh); in-service monitoring; on radar vacate within 10 s, 30-min non-occupancy, and the whole mesh moves to the next pair of the same hashed sequence (mesh channel switch with the OpenWrt mesh-DFS patches 010/011/012, V-NET-9; ADR-063); if no pair is available `mesh5` goes down, `mesh24` keeps the mesh and the dashboard raises an alarm; back to the first pair after non-occupancy ends. Weather-radar pairs 116+120 / 124+128 are never used (assumption A-REG-3); 5150–5350 MHz and 140+144 are not used. The card's DFS-master certification is checked with vendor EU DoC + EN 301 893 (master DFS) + EN 300 328 v2.2.2 reports before the card decision at WPR.1 (V-HW-11; the AW7916 FCC grant has no DFS bands; ADR-061). | M | v1 | Sim (T24), Bench (T24) |
| REQ-REG-04 | Profiles `fcc` and `ham-us` are a later phase (L5); `ham-it` is dropped. Values (ADR-068): **`fcc`** — `mesh24` ch 1+5 HE40; `mesh5` 149+153 (UNII-3, no DFS, any mounting incl. `uas`); 30 dBm conducted / 36 dBm EIRP (6 dBi rule: above 6 dBi gain reduce conducted power 1 dB per dB); new profile field `maxConductedDbm`; `tx = min(request, card_max, maxConductedDbm, maxEirpDbm − antenna_gain + feed_loss)`; `gatewayAllowed = true`; stock US regdb; crypto on. **`ham-us`** — `mesh24` = `fcc` values (ISM rules); `mesh5` 173+177 (5855–5895 MHz) via the custom signed `skein-ham` regdb (+ possible mt76 channel patch); power = card max (Part 97: minimum power necessary; no EIRP rule); DFS kept as a courtesy; no mounting rules; `uas` allowed (verify Part 97 airborne operation); encryption off; callsign ID at least every 10 min and in every gossip packet; `gatewayAllowed = true` with the encrypted-traffic warning. | M | L5 | Insp |

Regulatory assumptions (ADR-068; MIMIT is not consulted — owner: "assume everything is ok"). They replace V-REG-11, V-REG-14, V-REG-15 and the MIMIT enquiry:

| ID | Assumption |
|---|---|
| A-REG-1 | A portable DFS-master `ground` node carried inside a moving road vehicle is not an "installation in road vehicles" → allowed as `ground` (risk N12 accepted) |
| A-REG-2 | Hash-per-mesh uniform selection over 100+104 / 108+112 / 132+136 satisfies the EU uniform-probability / near-uniform-loading DFS rule |
| A-REG-3 | The weather-radar pairs 116+120 / 124+128 may be excluded |
| A-REG-4 | Italy's transposition (PNRF) matches EU 2022/179 as amended by 2022/2307 |

EU RED conformity assessment of the radio is permanently out of scope; operators remain responsible (§3.2, C-7).

### 5.8 Platform (PLT)

| ID | Requirement | Prio | Milestone | Verify |
|---|---|---|---|---|
| REQ-PLT-01 | Reproducible NixOS image for aarch64 from one flake; read-only root; no Nix daemon on device. | M | v1 | CI |
| REQ-PLT-02 | The same NixOS modules configure simulated and real nodes; only `skein.platform` differs. | M | v1 | CI |
| REQ-PLT-03 | Public GitHub repository, CI on every push (format, lint, unit tests, small-N simulation tests, aarch64 image build). | M | v1 | CI |
| REQ-PLT-04 | Licensing per README; REUSE-compliant headers. | S | v1 | CI |
| REQ-PLT-05 | The `x86-bench` platform (`skein.platform = "x86-bench"`: x86 mini PC + candidate Wi-Fi card, AW7916 / AW7990 benched in WPR; bench box and card decided at WPR.1) runs the same NixOS modules and services as the SoM nodes; its node ID is set at provisioning like on every node, and the dashboard suggests one from `/etc/machine-id` (persisted in `/persist`; ADR-079); it stays as a regression rig after MR. | M | v1 | CI, Bench |
| REQ-PLT-06 | Kernel = latest stable mainline (ADR-062), pinned per Skein release and bumped at each mainline release; CI builds the next kernel early; NixOS 26.11 (`linuxPackages_latest`). Out-of-tree batman-adv (+ fast-repair patch), the wpa_supplicant patches and the Wave5 firmware (`cnm/wave521c_k3_codec_fw.bin`) keep up with every bump. | M | v1 | CI |

### 5.9 v2 hardware (HW2)

| ID | Requirement | Prio | Verify |
|---|---|---|---|
| REQ-HW2-01 | One custom carrier board (KiCad, CERN-OHL-S) for both handheld and vehicle/tripod form factors; modified off-the-shelf enclosures. | M | Insp |
| REQ-HW2-02 | Power from PRC-148/152 twist-lock pack (3S Li-ion, ~70 Wh) or 8–28 V DC (vehicle); reverse/surge protection. The battery interface reuses the community design (ADR-067): KiCad battery board (github.com/mattronix/battery-board, CERN-OHL-W-2.0: battery-side fuse; radio-side P-FET reverse polarity + 5 mΩ shunt + INA226) and the twist-lock mechanics of the OpenMANET enclosures repo (CC BY-NC 4.0: a licence compatible with CERN-OHL-S is requested from the authors; reference only until granted). | M | Bench |
| REQ-HW2-03 | Handheld runtime 6–8 h on the ~70 Wh pack with moderate traffic → average power ≤ 8.5 W; "moderate traffic" = 10 % PTT duty + PLI + 1 LQ video viewer + both bands active. | M | Bench |
| REQ-HW2-04 | Battery swap = reboot (no hold-up); power-on to mesh-up on `mesh24` < 20 s (`mesh5` follows after the 60 s DFS CAC). | M | Bench |
| REQ-HW2-05 | Connectors: 2× dual-band SMA (card ports 1–2) + 1× SMA for card port 3 (5 GHz RX; a dual-band antenna is acceptable) per the AW7916 port map (ADR-067; open: count if a card other than the AW7916 is chosen at WPR.1), no diplexers unless the card needs them; 1× GNSS SMA; HD-BNC (3G-SDI); NATO 6-pin audio receptacle (panel U-283/U class, ADR-066); USB-C (EUD); sealed Ethernet field connector (gateway WAN; Ethernet is a G1 must-have); debug UART. | M | Insp |
| REQ-HW2-06 | Controls: volume encoder (push = mute), talkgroup encoder (16 positions, detented), status LED with MPU5-like colour semantics. | M | Bench |
| REQ-HW2-07 | Native I2S audio codec behind the NATO 6-pin front end (ADR-066): mic input for low-impedance dynamic mics (5–150 Ω, 50–107 µV class), no DC bias, 40–60 dB low-noise preamp; earphone drive 10 Ω–1 kΩ; switchable 3.3 V current-limited accessory power (pin per V-HW-10); electret headsets via a powered in-line PTT. | M | Bench |
| REQ-HW2-08 | Wi-Fi card thermal design (chosen at WPR.1; AW7916 ~9–10 W max, AW7990 8.7 W typical / 13.6 W max, WLE7002E25 8 W max) with temperature metrics; the PCIe slot supplies 3.3 V ≥ 3 A (set at WPR.1: ≥ 4 A at 3.3 V if the AW7990 is chosen). | M | Bench, Insp |

## 6. Milestone definitions

| ID | Name | Exit criteria (summary — details in `09-roadmap.md`) |
|---|---|---|
| M0 | Bootstrap | Repo, flake, CI, docs, Rust workspace skeleton green; `etsi` profile with `mounting` (`ground` / `uas`), hashed DFS channel plan and Nix assertions |
| M1 | Simulation core | 50-node sim (native 2.4 + 5 GHz radios) runs scenarios; core services (radiod incl. gateway, gossipd, linkd, pttd, cotd, dashboard) work in sim; timer/overhead study done (WP2.9, T11); fast-repair patch (Part A) validated in sim (WP2.10, replaces gate G2; not blocked by V-PAT-1) |
| MR | x86 RF bench | WPR done: **WPR.1 decides the Wi-Fi card** (vendor EU DoC + EN 301 893 master-DFS + EN 300 328 reports, V-HW-11; AW7916 and AW7990 benched for power, mesh stability, DFS) **and the x86 bench box**; 3–4 x86 mini PCs + cards with the same modules; soak on both bands, DFS on the `mesh5` channel, multicast with real ATAK/iTAK (incl. V-EUD-5, V-EUD-6), airtime, MTU and fast repair on air measured; ranges measured on the bench and published; the bench stays as a regression rig (ER-SU trial removed, ADR-063) |
| G1 | SoM decision gate | Scored decision recorded (ADR superseding ADR-006), including the hard criterion "PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot (card power via an externally powered riser acceptable)" (ADR-067) and Ethernet as a must-have; 1 eval kit smoke-tested; 5 more ordered |
| M2 | SoM bring-up | WP3–WP7 done on at least 2 kits: Skein image boots on the SoM eval kits (latest stable kernel, V-PLT-6); dual-band mesh up on the chosen card (WPR results ported); video (SDI→H.264, fixed ladder, node-local RTSP), voice (headset on the NATO 6-pin adapter), EUD (USB-C gadget, NCM + ECM), GNSS and position sharing working |
| M3 | Bench mesh | 6 nodes on the conducted rig (diplexers, ADR-058) + OTA; one DFS `mesh5` across all `ground` nodes incl. radar move, `uas` node on `mesh24` only; QoS/overhead/failover/gateway failover measured |
| M4 | **v1** | v1 acceptance test (§7) passes |
| M5 | Carrier rev A | v2 board brought up; enclosures; battery; PD; knobs |
| M6 | v2 field | Walking, convoy and elevated-relay trials pass |

## 7. v1 acceptance test (AT-v1)

Setup: 6 eval-kit nodes A–F on the conducted rig (ADR-058, ADR-067), topology chain A–B–C–D–E plus branch C–F, card
ports 1–2 cabled through diplexers and port 3 directly to the 5 GHz network, profile `etsi`, all nodes `ground` (one
DFS 5 GHz channel).

| Node | Mounting | Attached / role |
|---|---|---|
| A | ground | Tripod-style SDI source + gateway 1 (Ethernet uplink, advertised 100 Mbit/s) |
| B | ground | TP-120 headset via an in-line PTT on the NATO 6-pin adapter |
| C | ground | Relay |
| D | ground | Gateway 2 (advertised 10 Mbit/s) |
| E | ground | Android: ATAK + Vx + Mumla (best-effort); mobile data off |
| F | ground | iPhone (iOS 18+): iTAK connected to the node-local CoT TCP endpoint `10.73.255.254:8087` + "Mumble (new)" |

| Step | Action | Pass condition |
|---|---|---|
| 1 | Power on all nodes | All 6 nodes appear in each dashboard within 60 s on `mesh24`; `mesh5` up after CAC (≤ 60 s more) |
| 2 | EUDs connect over USB-C | EUD DHCP lease from its own node; ping across ≥ 3 hops |
| 3 | PLI | EUD markers (E via multicast, F via CoT TCP) + radio markers only for nodes without EUD (A, B, C, D) |
| 4 | GeoChat | Messages both ways |
| 5 | PTT TG1 | Headset ↔ Android (Vx) ↔ iPhone (Mumble); talker ID; latency ≤ 300 ms |
| 6 | Dual-watch | E on TG1 + TG2 hears both (REQ-PTT-01) |
| 7 | Late join | E switches to TG1 mid-transmission and hears the rest (REQ-PTT-05) |
| 8 | Video | One "auto" entry per source plays on ATAK and iTAK via node-local RTSP; fading the C–D 5 GHz path makes viewers beyond C switch to LQ (and back) without stalls > 2 s |
| 9 | Load | Voice ≤ 400 ms while HQ video flows |
| 10 | Failover | Fade the 5 GHz path C–D (5 GHz attenuator only) → traffic continues on 2.4 GHz; reroute p95 ≤ 1.5 s |
| 11 | Gateway | E selects gateway A (higher advertised bandwidth), Internet works; pull A's uplink → E moves to D ≤ 30 s; EUD default-route toggle works |
| 12 | Update | Update via USB-C + forced rollback |
| 13 | Radar | Radar injection on one node → the whole mesh moves to the next pair of the hashed sequence; `mesh24` keeps traffic flowing meanwhile |
| 14 | Power-pull | Pull power 20× on one node → it boots, config intact |

Plus: one node set to `uas` → `mesh5` off on it, still reachable via `mesh24`.
