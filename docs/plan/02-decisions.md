# 02 — Decision Log (ADRs)

Format: **Decision** · *Why* · Rejected alternatives · Consequences. Status is "Accepted" unless noted.
To change a decision, add a new ADR that supersedes the old one; do not edit history.
Old ADRs carry a marker **[Superseded by ADR-x]** (no longer valid) or **[Amended by ADR-x]** (partly changed; the
newer ADR wins where they conflict). Revision 2 decisions (ADR-037 … ADR-054), Revision 2.1 decisions (ADR-055 …
ADR-060) and Revision 2.2 decisions (ADR-061 … ADR-070) are at the end of this file.

## Project

**ADR-001 Name, licenses, hosting.** Codename **Skein**. Software **AGPL-3.0-or-later**; code that must be
GPL-2.0-compatible (kernel modules, device trees, kernel patches if ever needed) **GPL-2.0-only**; hardware
**CERN-OHL-S-2.0**; documentation **CC-BY-SA-4.0**. Public GitHub repo, GitHub Actions.
*Why:* strong reciprocity for software and hardware; GitHub has free arm64 runners for public repos.
Rejected: MIT/Apache (permissive), MPL. Consequences: REUSE headers; contributions under DCO sign-off; AGPL obligations apply to anyone running modified versions as a network service (including the dashboard).

**ADR-002 Solo, full-time, milestone-driven, no dates.** Consequences: roadmap is ordered by dependency, not calendar.

## Radio and hardware

**ADR-003 Multi-radio COTS instead of SDR.** **[Superseded by ADR-037]** HaLow (sub-GHz) for range + Wi-Fi 6 5 GHz for throughput, bonded by batman-adv.
*Why:* developer skill set is software/networking; MPU5's PHY is 802.11n-class OFDM anyway (see `04-networking.md` §1); two bands give channel diversity a single-radio MPU5 lacks.
Rejected: ADRV9002 + Zynq SDR (years of FPGA work), frequency-translated ath9k (RF design), OEM modules (Doodle Labs/Silvus: closed).
Consequences: no licensed bands, no anti-jam, limited TX power; regulatory limits shape everything (EU especially).

**ADR-004 HaLow = Morse Micro MM8108 on Gateworks GW16167 (M.2 E-key, USB 2.0).** **[Superseded by ADR-037]**
*Why:* best available HaLow silicon (26 dBm integrated PA, up to 8 MHz/43 Mbps PHY), Linux `morse_driver`, 802.11s support (beta), certified card.
Rejected: MM6108 (older), Newracom (weaker Linux mesh story), SDIO attachment (3.3 V vs M.2 1.8 V signalling trap).
Consequences: vendor firmware blob; mesh support is beta (risk R1).

**ADR-005 5 GHz = MediaTek MT7915/MT7916 (mt76), e.g. AsiaRF AW7915-NPD / AW7916-NPD (mini-PCIe) or -AED (M.2 E).** **[Superseded by ADR-037]**
*Why:* healthiest open driver with 802.11s mesh; DFS; 2x2/3x3.
Rejected: MT7921/MT7922 laptop cards (no mesh-point support), ath9k 3x3 with out-of-tree narrow-channel patch (older 802.11n; reconsider only if range demands it), Qualcomm ath10k/ath11k (mesh quirks, firmware).
Consequences: firmware rate control (less per-packet visibility); **high power draw (AsiaRF lists 4–8 W average, 9 W max for AW7915-NPD)** → v2 runtime risk R6.

**ADR-006 Compute = TI AM67A; SoM vendor decided at gate G1.** **[Amended by ADR-050]** (Status: *Proposed* until G1.)
*Why AM67A:* Wave5 H.264/H.265 encoder with a mainline V4L2 driver, PCIe Gen3 x1, USB 3, 4x CSI-2, dual GbE, 4 TOPS DSP for future video AI.
Rejected: i.MX 8M Plus (encoder not in mainline), i.MX 95 (newer, less mature), Rockchip (supply-chain trust, mainline encoder gaps).
Candidates: PHYTEC phyCORE-AM67x (connector SoM, phyBOARD kit ≈ $425, BSP Linux 6.18/U-Boot 2026.01), TQ TQMa67xx (HDI connector or LGA, STKa67xx kit), Ezurio Carbon AM67 (OSM-MF 45x30 mm solder-down, shipping Q4 2026). Criteria and weights in `06-hardware.md` §2.

**ADR-007 v1 runs on evaluation kits; custom carrier is v2.** *Why:* de-risk software and integration before PCB work; "ATAK end-to-end" is the v1 definition.

**ADR-008 Headset in v1 via a CM108-class USB audio interface with GPIO.** **[Amended by ADR-066]**
*Why:* works on any eval kit, mic preamp + speaker amp + HID GPIO for PTT/COS, same hardware used by ham RoIP (AllStarLink) → easy L1 RoIP later. v2 uses a native I2S codec.

**ADR-009 Video input = Antmicro open SDI→MIPI CSI-2 bridge (Semtech GS2971A + Lattice CrossLink).**
*Why:* open hardware/gateware/driver (Apache-2.0). Consequences: driver port to TI CSI-RX, format conversion (4:2:2 10-bit → encoder input) and Lattice toolchain dependence (risk R4/R5).

## Operating system and software

**ADR-010 NixOS immutable appliance.** erofs root + dm-verity, A/B slots, systemd initrd, `/persist` for state, no Nix on device, images built with `image.repart`.
Boot/update path: U-Boot (EFI) → systemd-boot → UKI; A/B via systemd-boot boot counting; updates with `systemd-sysupdate` from a local directory.
Fallback if U-Boot EFI is impractical on the chosen SoM: U-Boot FIT + RAUC with U-Boot boot counting.
*Why:* reproducibility, same modules for sim and hardware, NixOS VM tests. Rejected: Yocto (heavier workflow), Buildroot (less composable), OpenWrt (good mesh tooling but weaker for multimedia/containers and declarative multi-node tests).

**ADR-011 Kernel = latest mainline LTS (6.18 at time of writing — verify) with minimal board patches; batman-adv from the pinned out-of-tree release (nixpkgs `batman_adv` module).** **[Amended by ADR-038, ADR-062]**
*Why:* features (multicast packet type, OGM aggregation) independent of kernel version.

**ADR-012 Rust for all Skein daemons** (edition 2024, tokio, tracing, serde/toml, prost, axum). C only where reusing existing projects (umurmur, wpa_supplicant).

**ADR-013 Dashboard = axum + htmx, server-rendered.** No JS build toolchain; small binary; works on any browser incl. phones.

**ADR-014 Local IPC = HTTP/JSON over Unix sockets per daemon (`/run/skein/<svc>.sock`) + Prometheus text metrics.**
*Why:* debuggable with `curl --unix-socket`, no D-Bus dependency. Rejected: D-Bus (heavier), gRPC (codegen + HTTP/2 for little gain locally).

**ADR-015 Mesh-wide node metadata via own `skein-gossipd` (protobuf over multicast).** **[Reaffirmed by ADR-046]**
*Why:* rate/size control for the HaLow airtime budget. Rejected: alfred (fixed behaviour, C, less control).

**ADR-016 Configuration = per-node dashboard; persisted in `/persist/skein/node.toml`; Nix provides defaults and invariants.** No mission bundles, no over-mesh config push.

**ADR-017 Updates = USB-C only** (update artefacts via dashboard upload or `skeinctl update` over SSH on the USB link; installed by systemd-sysupdate).

**ADR-018 No management authentication (lab only); SSH key-only.** Dashboard shows a permanent "LAB MODE — NO AUTH" banner. Revisit before any non-lab use.

**ADR-019 Logs volatile; metrics scraped live.** journald in RAM; Prometheus endpoint; test harness records from a laptop.

## Networking

**ADR-020 Underlay = 802.11s mesh point, `mesh_fwding=0`, SAE via wpa_supplicant, on both bands.** HWMP forwarding disabled; batman-adv does routing.

**ADR-021 Routing = stock batman-adv B.A.T.M.A.N. V; no kernel patches; improvements in userspace (`skein-linkd`).** **[Superseded by ADR-038]**
Rejected (for now): patching batman (airtime-vector metric, fast repair, fisheye OGMs — documented in `04-networking.md` §18 (future options) as future research), writing a new protocol, L3 routing (Babel/OLSRv2: loses flat L2).
Decision point after M1: if timers + linkd cannot meet REQ-NET-06/07, reopen (G2).

**ADR-022 Flat IPv4 `10.73.0.0/16`; node N = `10.73.N.1`; EUD DHCP scope `10.73.N.100–199`; no gateway.** **[Amended by ADR-043; ADR-180 (docs/adr): IPv4 only, no IPv6 crosses `bat0` and the node sends none]** OpenMANET compatibility dropped.

**ADR-023 QoS by explicit skb priority.** **[Superseded by ADR-041]** batman-adv derives 802.1d priority from the top 3 DSCP bits, which puts EF voice into WMM AC_VI. Skein sets `skb->priority` (256 + UP) with nftables at the source: voice UP6 (AC_VO), SA UP5 (AC_VI), video UP0 (AC_BE), bulk/containers UP1 (AC_BK); plus tc rate caps.

**ADR-024 Control-traffic budget ≤ 10 % airtime per band; batman timers chosen by simulation (T11).** **[Amended by ADR-038, ADR-056]**

**ADR-025 EU: HaLow stays in the mesh** **[Superseded by ADR-037]** with duty-cycle enforcement and longer timers (see `05-regulatory-profiles.md`).

**ADR-026 Region selection is manual** **[Amended by ADR-039]** (dashboard). Profiles are data in Nix with assertions; `skein-radiod` re-validates at runtime.

## Applications

**ADR-027 Voice = RTP/Opus multicast talkgroups (16), dual-watch, Vx-compatible; `umurmur` per node bridged by `skein-pttd`.** **[Amended by ADR-044]**
*Why:* no central server; ATAK Vx speaks multicast natively; Mumble covers iOS and non-ATAK Android.

**ADR-028 Video = H.264 only, UDP MPEG-TS multicast, 2 renditions, IGMP-subscribed.** **[Amended by ADR-045]** AV1 dropped (no hardware encoder on AM67A, poor client support). H.265 not used (client compatibility).

**ADR-029 EUD link = USB-C gadget (CDC-ECM + CDC-NCM), globally-administered host MAC.** **[Amended by ADR-065]** No Wi-Fi AP, no Bluetooth in v1.

**ADR-030 Radio PLI published as CoT** **[Amended by ADR-047]** on ATAK SA multicast by `skein-cotd`.

## Verification

**ADR-031 Simulator = mac80211_hwsim + wmediumd + systemd-nspawn NixOS containers, 50 nodes, HaLow airtime emulated** **[Superseded by ADR-049]** (2.4 GHz hwsim radios restricted to 1–2 Mbps legacy rates, or hwsim S1G band if usable — verify).

**ADR-032 Bench = conducted RF rig (cables, splitters, programmable attenuators, shield boxes) + over-the-air.** **[Amended by ADR-058]**

## Scope

**ADR-033 Permanently out of scope:** **[Amended by ADR-054, ADR-068]** SDR/custom waveform, anti-jam/LPI/LPD, certified crypto/zeroize, Android runtime, regulatory certification, AV1,
recording (video/voice) on the radio, a supported on-radio TAK server (users may run one in a research container, unsupported).

**ADR-034 Later phases:** **[Amended by ADR-039, ADR-043]** L1 RoIP/LMR, L2 ATAK plugin, L3 Bluetooth, L4 Internet uplink/BLOS (batman over WireGuard + VXLAN/gretap).
Unscheduled candidates (not out of scope, not planned): video decode/HDMI output, IPv6 mesh services.

**ADR-035 Video capacity plan: up to 2 simultaneous video sources per mesh;** high rendition encoded at 1080p30 or 720p60 (from 1080p60 SDI), ≤ 5 Mb/s each.

**ADR-036 One EUD per radio** **[Amended by ADR-065]** (single USB-C gadget link). More EUDs per radio would need Wi-Fi/Bluetooth (later).

## Revision 2 (2026-12-16)

Trigger: a deep analysis of OpenMANET (open-source HaLow + 802.11s + batman-adv MANET, github.com/OpenMANET:
OpenWrt 24.10 + Go daemon `openmanetd`, Pi/CM4 + Morse MM6108/MM8108, ~2 maintainers, deployments ≤ ~6 nodes) and
of the batman-adv source. Summary in `README.md` → "Revision history". Where these ADRs conflict with older ADRs or
with older text in the topic documents, these ADRs win.

**ADR-037 Radio = one MediaTek MT7916 dual-band Wi-Fi 6 card; HaLow removed from the project.** **[Amended by ADR-061, ADR-063]** Supersedes ADR-003,
ADR-004, ADR-005, ADR-025.
HaLow is removed in all phases. Each node has one MT7916 card: AsiaRF AW7916-NPD (mini-PCIe) or AW7916-AED (M.2
A/E-key, 3052); the reference is the MT7916 chip. Two 802.11s mesh interfaces, both in batman-adv: `mesh24`
(2.4 GHz, HE40) and `mesh5` (5 GHz; NPD: 3T3R, 2 spatial streams; AED: 2T3R, third chain RX-only, may serve
zero-wait DFS). 6 GHz is not used. HE ER-SU (extended range) is investigated on the bench (V-NET-10). TX
beamforming is off on the mesh interfaces.
*Why:* EU HaLow mesh is practically unusable — the 2.8 % duty cycle applies to mesh points (OpenMANET EU build:
4/20 pings, 11–32 s; Morse: "we do not support mesh in EU"). The Morse driver is built against OpenWrt backports
and shows USB −110 enumeration bugs on 2.2.3, a relay MMRC wedge above 4 Mb/s, an MPDU of ~1584 B (MTU problems)
and a metric bias against mt76. mt76 stays the healthiest open driver with 802.11s mesh (ADR-005), and one MT7916
card provides both bands.
Rejected: HaLow (MM6108/MM8108) for the reasons above; 6 GHz (shares the 5 GHz radio; VLP rules unsuitable); the
cards already rejected in ADR-005 (MT7921/MT7922, ath9k, ath10k/ath11k).
Consequences: range/NLOS loss without HaLow, EU 2.4 GHz limited to 100 mW and vehicle 5 GHz to 25 mW (risk N3;
ranges are measured, ADR-052); dual-band card power 5–9 W (N6); one card is a single point of failure for both bands
(N8); mt76 MT7916 mesh stability (N1) is checked first on the x86 RF bench (ADR-050); AW7916 spec discrepancies
(IPEX count, AED size, current draw; N11, V-HW-8); HaLow risks (R1, R2) and verification items are closed.

**ADR-038 Routing = batman-adv B.A.T.M.A.N. V + one local kernel patch "fast repair".** **[Amended by ADR-056]** Supersedes ADR-021;
amends ADR-011, ADR-024.
The patch is carried in `nix/pkgs/batman-adv/patches` (not upstreamed) behind the module parameter `fast_repair`
(default 1 in Skein).
- Part A: route comparison uses router throughput = min(stored OGM path throughput, current ELP link throughput
  EWMA of that neighbour).
- Part B: on a neighbour-dead event (cfg80211 station gone / −ENOENT, ELP throughput 0, or no ELP for
  k × `elp_interval`, k = 3) re-select the router immediately for all originators routed via that neighbour,
  choosing the best neighbour whose last OGM seqno is within `BATADV_OGM_MAX_ORIGDIFF` of the newest; else clear
  the route. `skein-linkd` removing a peer triggers Part B.
- Timers: `orig_interval` 1000 ms, `elp_interval` 1000 ms on both hard interfaces; `bonding` 0;
  `aggregated_ogms` 1. `mesh24` is batman-adv's primary hard interface (the common band across mounting classes).

*Why:* stock batman-adv switches next hop only on OGM reception; switching to a worse neighbour after the router
dies needs `BATADV_OGM_MAX_ORIGDIFF` (5) newer seqnos, so failover takes up to 5 × `orig_interval`, and the stored
router throughput is stale. That cannot meet REQ-NET-07 (< 1 s).
Rejected: stock batman-adv with userspace-only improvements (ADR-021); other routing protocols (ADR-051).
Consequences: ADR-011 now reads "pinned out-of-tree batman-adv release + the Skein patch" (GPL-2.0-only, ADR-001);
ADR-024's ≤ 10 % budget stays and is checked with these timers by T11 (WP2.9); gate G2 is replaced by WP2.10 (patch
+ sim validation) in M1; the simulator loads the same patched module (ADR-049); T3/T12 run with and without fast
repair; risk N5 (correctness, loops, carry burden on batman upgrades) is mitigated by sim churn tests, the module
parameter and a pinned release (R22).

**ADR-039 Regulatory: v1 supports only the `etsi` profile, with mounting classes.** **[Amended by ADR-055, ADR-068]** Amends ADR-026 and ADR-034.
v1 supports only `etsi` (EU, Italy as reference): regdomain IT with the signed custom wireless-regdb variant
`skein-ism`, whose IT entry permits 5150–5250 MHz outdoor (EU 2022/179 "limited outdoor use"); Skein enforces the
mounting conditions at runtime. `fcc` and `ham-us` move to later phase **L5** (kept as an appendix); `ham-it` is
dropped permanently. The per-node setting `mounting` = `handheld` | `tripod` | `vehicle` selects the 5 GHz channel,
power and DFS use; `mesh24` is shared by all mounting classes and bridges them. Selection stays manual (ADR-026).

| Interface / mounting | Channels (40 MHz) | Max EIRP | DFS |
|---|---|---|---|
| `mesh24`, all classes | 1+5 (HE40, 2402–2442 MHz) | 20 dBm (100 mW) | no |
| `mesh5`, `handheld` | 36+40 (5170–5210 MHz) | 23 dBm (200 mW) | no |
| `mesh5`, `tripod` | 100+104 (5490–5530 MHz); fallback 132+136 | 27 dBm (500 mW, no-TPC value) | yes, CAC 60 s |
| `mesh5`, `vehicle` | 149+153 (5735–5775 MHz) | 14 dBm (25 mW, SRD EN 300 440) | no |

TX power per band and node: `tx_total_dBm = min(requested, card_max, max_EIRP − antenna_gain_dBi + feed_loss_dB)`;
the EIRP limit applies to the total of all chains (mt76 semantics to verify, V-REG-10).
*Why:* EU 5 GHz rules depend on mounting: vehicles are barred from 5470–5725 MHz as mesh nodes; 5150–5250 MHz is
limited outdoor use only without fixed outdoor or vehicle-exterior antennas; 5725–5875 MHz SRD at 25 mW is allowed
anywhere. Italian amateur 5 GHz allocations are fragmented (5650–5670 status unclear, 5760–5770, 5830–5850), so
there is no 40 MHz channel; callsign in every packet and authorisation for unattended relays would also be needed.
Rejected: one 5 GHz channel plan for all mountings (breaks the vehicle/outdoor rules); DFS on mobile classes (CEPT
notes DFS may misbehave in motion; tripods are static); weather-radar channels 116–128 (10-min CAC); `ham-it`.
Consequences: each mounting class forms its own 5 GHz mesh and classes connect over `mesh24`; vehicle ↔ handheld
paths always include a 2.4 GHz hop (expect LQ video for such viewers); every tripod node is a DFS master (ETSI
ad-hoc = master) and needs the mesh-DFS wpa_supplicant patches carried by OpenWrt, packaged in Nix (V-NET-9), with
a deterministic fallback order (100+104 → 132+136 → …) so nodes do not scatter; build-time Nix assertions and
runtime validation in `skein-radiod` (T8, T28); T24 radar test; risks N2, N9, R17; V-REG-10 … V-REG-13; V-REG-9
(CEPT reciprocity) moves to L5; ADR-034 gains L5 (US profiles).

**ADR-040 802.11s link settings.** **[Amended by ADR-063]**
Both mesh interfaces unless noted: `mesh_fwding=0`; `mesh_nolearn=1` (if supported, V-NET-12); SAE with CCMP-128,
`ieee80211w=2`; basic rates 6/12/24 Mb/s (802.11b rates disabled); `beacon_int` 200 TU; `mcast_rate` 24 Mb/s;
`mesh_rssi_threshold` −80 dBm (`mesh24`) / −82 dBm (`mesh5`); `max_peer_links` 16; plink timeouts
(retry/confirm/holding) 255; `mesh_max_inactivity` 30 s; fixed channels (never auto); MTU 1560 on `mesh24`/`mesh5`
so `bat0` carries 1500 without fragmentation (verify on mt76, V-NET-3; fallback: `bat0`/`br0` 1460 + MSS clamp +
DHCP option 26); MSS clamping on the gateway WAN regardless; distance (ACK timeout) `mesh24` 5000 m, `mesh5` 3000 m
(verify support, V-NET-2); fq_codel + AQL (mac80211 defaults on mt76).
batman-adv options: `routing_algo` BATMAN_V; `orig_interval` 1000; `elp_interval` 1000 (both hard interfaces);
`aggregated_ogms` 1; `multicast_mode` 1; `multicast_fanout` 16; `distributed_arp_table` 1; `bridge_loop_avoidance`
1; `bonding` 0; `fragmentation` 1; `hop_penalty` default (15); `gw_mode` server (gateways) / client (others);
`fast_repair=1` (module parameter, ADR-038).
*Why:* OpenMANET lessons: beacon/peering/`mcast_rate` tuning, plink timeouts 255 (avoid the 300 s SAE peer block),
RSSI threshold per band, fixed channels, MTU discipline + MSS clamp. The v0.1 overhead model missed 802.11s
beacons, ELP unicast probes (2 × 200 B per idle neighbour per ELP interval; cannot be disabled in stock batman-adv),
peering frames and the 3× wireless rebroadcast of flooded frames.
Rejected: automatic channel selection; 802.11b basic rates; default plink timeouts (300 s SAE peer block).
Consequences: T11 counts beacons, ELP probes, peering, 3× rebroadcast and gossip (REQ-NET-06); REQ-NET-12 and T25
cover MTU/MSS; V-NET-2, V-NET-3, V-NET-8, V-NET-12.

**ADR-041 QoS by DSCP precedence classes.** Supersedes ADR-023.
DSCP precedence → 802.1d UP → WMM AC, preserved at every batman-adv hop:

| Class | DSCP | UP | AC | Marked by | Cap |
|---|---|---|---|---|---|
| Voice (PTT RTP/RTCP, Mumble bridge, Vx) | CS6 (48) | 6 | VO | `skein-pttd` sockets; nft rewrite for EUD traffic to 239.73.16.0/24 | — |
| SA (CoT, GeoChat, gossip) | AF41 (34) | 4 | VI | daemons; nft rewrite for EUD traffic to 239.2.3.1 / 224.10.10.1 | — |
| Video (MPEG-TS) | CS3 (24) | 3 | BE | `skein-videod` | 5 Mb/s per node (tc police) |
| Default | CS0 | 0 | BE | — | — |
| Bulk (containers, updates, EUD Internet via gateway) | CS1 (8) | 1 | BK | nft (cgroup/uid, gateway forward) | 2 Mb/s per node default |

Other EUD traffic is rewritten to CS0 on `usb0` ingress unless it matches the voice/SA rules (phones cannot
self-promote). batman-adv OGM/ELP use TC_PRIO_CONTROL (kernel).
*Why:* batman-adv re-derives the skb priority from the DSCP precedence at every relay hop, so a priority set only
at the source (ADR-023) is lost after the first hop, while the DSCP class survives end to end.
Rejected: explicit skb priority at the source (ADR-023); EF (46) for voice (precedence 5 → AC_VI, as noted in
ADR-023).
Consequences: per-hop AC verified with captures (T13, V-NET-6); R9 closed into this design; video and default
traffic share AC_BE, video is capped.

**ADR-042 Multicast: listener-aware only, no flood fallback.** **[Amended by ADR-057; ADR-171 (docs/adr): batman's multicast packet type for every packet that fits, unicast copies only for larger ones; the exact size limit; ADR-180 (docs/adr): no MLD queries, only IPv4 and ARP across `bat0`]**
- batman-adv `multicast_mode=1`; `br0` multicast snooping on; IGMP/MLD querier enabled on every node (one active per
  mesh by election).
- The `usb0` bridge port is a permanent multicast router port (`multicast_router 2`): the EUD receives all multicast
  that reaches its node, independent of EUD IGMP behaviour.
- Every node's `skein-cotd` joins ATAK SA (239.2.3.1) and GeoChat (224.10.10.1); `skein-pttd` joins its primary and
  secondary talkgroups; `skein-gossipd` joins 239.73.0.1 — these groups reach nodes regardless of phone IGMP.
- Video groups are joined only by real viewers (EUD IGMP via snooping) and delivered only to subscriber nodes.
- Delivery: ≤ 16 subscriber nodes → batman-adv unicast copies (link-layer ACK/retry, full rate); more → batman-adv
  multicast packet type if packet + 6 B per destination ≤ 1280 B (voice ~150 B fits even with 50 destinations);
  else flood. CoT and gossip packets are kept ≤ 900 B. (Resolved by ADR-057: video uses 4 × 188 B datagrams that
  fit the multicast packet type up to ~70 subscriber nodes, so it is not flooded; "no flood fallback" means no
  deliberate flooding policy; residual flooding of oversized EUD-originated packets is accepted and measured in T7.)
- Bridge filter (nftables bridge family): drop DHCP (67/68) across `bat0`; drop NetBIOS 137/138, SSDP 1900,
  LLMNR 5355 and IPv6 RA from EUDs towards `bat0`; rate-limit mDNS 5353 to 10/s.

*Why:* the batman-adv multicast packet type is limited to 1280 B including 6 B per destination, so MPEG-TS
datagrams (7 × 188 B) never fit → unicast copies when ≤ `multicast_fanout` (16) subscribers. OpenMANET gave up
listener-aware multicast (ATAK SA asymmetric/disappearing) and floods; its voice loses 5–10 % at 3 nodes because
broadcast frames are unacknowledged and sent at the lowest rate. Node-side subscriptions and the `usb0` router port
remove the dependency on phone IGMP behaviour.
Rejected: flooding all multicast (OpenMANET); a flood fallback when listener state is missing; relying on EUD IGMP
for SA, GeoChat and voice.
Consequences: REQ-NET-04, REQ-SA-02; T22 (EUD that never sends IGMP); risk N4, checked early on the x86 RF bench with
real ATAK/iTAK (V-NET-11).

**ADR-043 Gateway/uplink in v1 (pulled forward from L4).** Amends ADR-022, ADR-034.
- Gateway node: its Ethernet port is the WAN (DHCP client); nftables NAT masquerade `br0` → WAN; WAN input policy
  drop (established/related only); no forwarding WAN → mesh; MSS clamp; batman-adv `gw_mode` server with the
  configured uplink bandwidth. Several gateways may be active at once.
- Other nodes: `gw_mode` client (default `gw_sel_class`); `skein-radiod` reads batman-adv's selected gateway
  (originator MAC) → node ID N → default route via `10.73.N.1` on `br0`. Deterministic locally-administered MACs
  (NN = node ID in hex): `mesh24` = `02:73:00:NN:00:24` (also the batman-adv originator, primary hard interface),
  `mesh5` = `02:73:00:NN:00:05`, `bat0`/`br0` = `02:73:00:NN:00:01` — no gossip dependency. DNS: local dnsmasq
  forwards to the gateway's dnsmasq; chrony may add Internet NTP servers when a gateway exists. Failover target
  ≤ 30 s (REQ-NET-13).
- batman-adv gateway client mode intercepts EUD DHCP requests → the bridge filter drops DHCP towards `bat0` first,
  so each node keeps serving its own EUD.
- Per-node "EUD default route" toggle, default off: off = DHCP gives no router option (the phone keeps cellular for
  Internet); on = DHCP option 3 = `10.73.N.1`, the node forwards to the selected gateway (`send_redirects=0`), EUD
  Internet traffic is marked bulk (CS1) and capped.

*Why:* batman-adv's gateway mode already selects a gateway per node (OpenMANET lesson: batman-driven gateway
selection), and the deterministic MACs make the originator → node → address mapping static.
Rejected: gateway selection or address management negotiated over gossip (OpenMANET's gossip-negotiated IPAM with
reboots); a default route for EUDs by default.
Consequences: ADR-022's "no gateway" no longer holds (addressing unchanged); L4 (ADR-034) shrinks to BLOS
mesh-over-IP; ADR-018 lab mode is unchanged but gateways drop all WAN input; REQ-NET-13, REQ-MGT-03; T23.

**ADR-044 Voice media path on GStreamer.** **[Amended by ADR-065, ADR-066]** Amends ADR-027.
`skein-pttd` keeps the talkgroup model of ADR-027 (16 TGs, dual-watch with TX on primary, Vx-compatible multicast,
`umurmur` per node) and builds the media path on GStreamer (gstreamer-rs):
- Elements: `alsasrc`/`alsasink` (CM108 USB audio in v1), `opusenc`/`opusdec`, `rtpopuspay`/`rtpopusdepay`,
  `rtpjitterbuffer`, `audiomixer`, `udpsrc`/`udpsink` multicast (DSCP CS6).
- Opus 48 kHz mono, 20 ms frames, PT 111, 24 kb/s default; in-band FEC on with the packet-loss hint adapted 10–30 %
  from jitter-buffer gap statistics (EWMA); FEC is **decoded** (`opusdec` `use-inband-fec`) + PLC up to 200 ms;
  DTX off.
- RTP: marker bit only on the first packet of a talkspurt; continuous timestamps; per-node SSRC. RTCP SR + SDES
  (CNAME, NAME = callsign) every 5 s and once at talkspurt start (immediate talker ID).
- Jitter buffer adaptive 40–120 ms; starts on any packet (late join); resets on SSRC change.
- Floor control per TG: busy if a non-local SSRC was heard within 300 ms → local PTT refused with a busy tone.
  Collisions: lock to the first talker for the talkspurt; ignore other SSRCs until 300 ms of silence.
- Dual-watch mix: primary 0 dB, secondary −6 dB; secondary ducked a further −12 dB while primary is active.
- Capture stays open; PTT only flips a TX gate; encoding off the audio thread; local tones (PTT start/stop, busy).
- Latency budget ~150–200 ms mouth-to-ear over 3 hops (capture 20, encode 5, network 30, jitter 60, playback
  40 ms); PTT key-up to TX ≤ 100 ms. Requirement stays ≤ 300 ms unloaded / ≤ 400 ms under video load.
- Headset: v1 Nexus TP-120 via CM108-class USB audio + HID GPIO (ADR-008 unchanged); v2 I2S codec.
- Mumble: `umurmur` per node + a `skein-pttd` bridge client (Rust Mumble protocol crate) mapping channels
  TG01…TG16 ↔ talkgroups.
- iPhone voice depends on a maintained iOS Mumble client (V-EUD-3) and is decided in WP6.4 after checking the App
  Store (iPhone voice via Mumble, or iPhone = SA + video only in v1). ATAK Vx multicast interop (Android) unchanged.

*Why:* reuse-first (ADR-048) — GStreamer provides the Opus, RTP, jitter-buffer and mixing elements; OpenMANET
lessons: always-open capture + TX gate, FEC loss adaptation, RTP correctness. In-band FEC only helps if the
receiver decodes it.
Rejected: a single multicast group for all talkgroups (OpenMANET); browser PTT, link-gated PTT cues and spoken
talkgroup announcements (declined, not in scope).
Consequences: REQ-PTT-01 … REQ-PTT-09; V-PTT-1, V-EUD-3; WP6.4 decides iPhone voice.

**ADR-045 Video: HQ and LQ as separate ATAK entries, with a rate feedback loop.** **[Amended by ADR-057, ADR-064]** Amends ADR-028.
- Path: 3G-SDI → Antmicro SDI→CSI-2 bridge → V4L2 → Wave5 H.264 (`v4l2h264enc`) × 2 renditions via GStreamer `tee`
  → `mpegtsmux` → `udpsink` multicast (7 × 188 B per datagram), DSCP CS3. H.264 only.
- HQ: 1080p30 or 720p60, 1–5 Mb/s adaptive. LQ: ≤ 480p, 0.25–0.8 Mb/s adaptive. Max 2 simultaneous sources per mesh
  (ADR-035).
- Each rendition is its own ATAK video entry ("\<call\> HQ", "\<call\> LQ") using camera marker type
  `b-m-p-s-p-loc` with `__video`/ConnectionEntry (protocol udp, multicast address/port) — the OpenMANET-proven
  format. Multicast playback in ATAK/iTAK to verify (V-VID-2/3); fallback: the viewer's own node relays the
  multicast stream as unicast UDP to its attached EUD over USB (no mesh cost; V-VID-5).
- Feedback loop per rendition, decision every 1 s:
  - ceiling = 0.35 × min path throughput to subscriber nodes (batman-adv), per active source;
  - first-hop counters (nl80211 tx failed/retries/expected throughput) for neighbours leading to subscribers;
    samples < 20 packets ignored;
  - receiver reports every 1 s from each subscriber node (a node monitors the stream only if its EUD joined the
    group, seen in the bridge mdb): MPEG-TS continuity-counter errors (loss %), max inter-arrival gap, local path
    throughput; unicast to the source on port 5610;
  - queue delay: node-to-node probes at video DSCP, chrony-synced timestamps, baseline = 60 s window minimum;
  - rule: loss > 2 % or queue > 150 ms or first-hop failures > 0.5 % → rate × 0.7 (at most every 2 s), remember the
    failing rate for 30 s; queue 50–150 ms → hold; 5 s clean → +100 kb/s every 2 s up to the ceiling;
  - a subscriber below the HQ floor (1 Mb/s) for 10 s is excluded from HQ decisions; the dashboard advises
    switching to LQ;
  - IDR forced when a new subscriber appears (max once per 2 s); encoder bitrate/IDR via V4L2 controls (verify
    Wave5 runtime bitrate change, V-VID-4);
  - status JSON with reason strings; deterministic decision-vector tests.

*Why:* OpenMANET lessons: a videorate-style control loop and the proven camera CoT format; two entries let a viewer
pick the rendition its path can carry (vehicle ↔ handheld viewers always cross a 2.4 GHz hop, ADR-039).
Rejected: codecs other than H.264 (ADR-028, unchanged).
Consequences: REQ-VID-03 … REQ-VID-09; T29; V-VID-2 … V-VID-5; risk R4.

**ADR-046 Gossip: own multicast protobuf gossip `skein-gossipd` with HMAC.** **[Amended by ADR-059]** Reaffirms ADR-015.
- UDP multicast 239.73.0.1:7373 on `br0`, TTL 1, DSCP AF41, protobuf (`crates/skein-proto`); every packet ≤ 900 B.
- Envelope: magic "SKG", version 1, node_id, boot_id (u64, random per boot), seq (u32), sent_at_ms (chrony time),
  callsign (optional; used later in ham profiles), mac (16 B truncated HMAC-SHA256, key = HKDF(mesh passphrase,
  "skein-gossip-v1")). The MAC gives integrity/authentication only, no encryption; on by default, disabled only in
  ham profiles (L5).
- Messages: NodeAnnounce (every 10 s ± jitter and on change: hostname, callsign, profile, mounting, sw version,
  primary and interface MACs, capability flags (gateway, video source, SDI, GNSS fix, EUD attached), gateway info
  (uplink up, bandwidth), position (incl. source gnss | eud), uptime, health flags; ~250 B); LinkSummary (every 30 s; per band up to 16 neighbours,
  channel busy %, control-airtime %; ≤ 600 B); TalkerEvent (talkspurt start/stop, rate-limited); VideoSource (every
  30 s and on change); SyncRequest (sent by a newly appeared node; others re-announce within random 0–3 s,
  rate-limited).
- Stale after 3 missed intervals, expired after 10; a new boot_id resets state; duplicate node_id with a different
  primary MAC → conflict flag (dashboard + ARP probe), never reboot; profile mismatch → dashboard warning.
- Consumers: dashboard, `skein-radiod` (dnsmasq hosts file), `skein-cotd`, `skein-pttd`, `skein-videod`. **Not**
  used for gateway selection (ADR-043).

*Why:* alfred was evaluated and rejected: all-primary sync grows ~N² (~245 KB/10 s mesh-wide at 50 nodes,
estimate); few-primaries mode leaves handheld islands stale. Own gossip costs ~2.5 KB/s mesh-wide at 50 nodes
(estimate).
Rejected: alfred; gossip-negotiated IPAM with reboots (OpenMANET).
Consequences: REQ-NET-14; T16 (convergence), T30 (spoofed/unsigned packets rejected).

**ADR-047 Situational awareness: one icon per person, camera markers, position sharing.** **[Amended by ADR-064, ADR-065]** Amends ADR-030.
- Radio marker: CoT type `a-f-G-U-U-S-R`, uid `SKEIN-<N>`, callsign = node callsign; every 10 s or 25 m of movement
  (× 3 slower under a congestion hint); stale 5 min; TAK protobuf mesh format (XML fallback); multicast egress
  pinned to `br0`.
- The radio marker is suppressed while an EUD is attached (USB link up + active DHCP lease + ARP reply); unattended
  relays and vehicles are still shown.
- Camera markers (two per video source, HQ and LQ) are always published when the source has a position.
- Position sharing: the radio uses its own GNSS first; without a fix it adopts the attached EUD's self-position (CoT
  from the EUD's IP only; only the EUD's own PLI uid, learned from its first self-report); with a fix it sends NMEA
  (GGA + RMC) to the EUD on UDP 4349 (per-node toggle, default on).
- GNSS: u-blox L1/L5 + PPS; gpsd + chrony; mesh time sync via chrony peering when no GNSS.

*Why:* one icon per person; OpenMANET lessons adopted: radio marker suppression, external CoT + NMEA on 4349.
Rejected: always showing the radio marker next to its EUD (two icons per person).
Consequences: REQ-SA-01, REQ-SA-04; V-SA-1 now checks type `a-f-G-U-U-S-R`.

**ADR-048 Reuse-first software.** **[Amended by ADR-063, ADR-064, ADR-081, ADR-178]** Use proven components and libraries; custom code is only thin glue.
`skein-radiod` stays a custom reconciler (user decision) but uses libraries (netlink, nftables JSON,
wpa_supplicant control interface).

| Function | Reuse | Custom |
|---|---|---|
| Link/mesh | wpa_supplicant (mesh + SAE; plus OpenWrt mesh-DFS patches), iw/nl80211 via neli/wl-nl80211 crates, batctl JSON / batman genl | `skein-radiod` reconciler (profile/mounting → configs; gateway routes) |
| Network | systemd-networkd (netdevs, bridge), nftables (JSON API / generated files), tc, dnsmasq | generated config |
| Telemetry | nl80211, batman netlink, prometheus-node-exporter (wifi collector), prometheus-client crate | `skein-linkd` decisions (gray zone, fast-repair trigger) |
| Gossip | prost, tokio, hmac/hkdf crates | `skein-gossipd` (own protocol, ADR-046) |
| Voice | GStreamer (gstreamer-rs), umurmur, Rust Mumble protocol crate, evdev/hidraw crates | `skein-pttd` control |
| Video | GStreamer (v4l2src, v4l2h264enc, tee, mpegtsmux, udpsink) | `skein-videod` control + feedback loop |
| SA | TAK protobuf definitions (takproto) + prost, quick-xml, gpsd, chrony | `skein-cotd` |
| EUD | usb-gadget crate (configfs) | `skein-eudd` (thin) |
| Dashboard | axum + askama + htmx | pages |
| Updates | systemd-sysupdate + systemd-boot boot counting | upload page |
| Simulator | mac80211_hwsim, wmediumd, Mininet-WiFi mobility/propagation models (ported) | `skein-sim` runner |
| Routing | batman-adv (pinned release) | fast-repair patch (ADR-038) |

*Why:* keeps the custom code that a solo developer (C-1, risk R14) must write and maintain small.
Rejected: custom implementations where a proven component exists; OpenWrt as base system (ADR-010); alfred
(ADR-046).
Consequences: `07-software.md` follows this map; reused components must have licences compatible with ADR-001.

**ADR-049 Simulator = mac80211_hwsim with native 2.4 + 5 GHz radios.** Supersedes ADR-031.
mac80211_hwsim with native 2.4 GHz and 5 GHz radios, wmediumd, mobility/propagation models borrowed from
Mininet-WiFi (reimplemented/ported), and the same patched batman-adv module as hardware. The non-HaLow parts of
ADR-031 stay (systemd-nspawn NixOS containers, 50 nodes). Scenarios gain per-node mounting; new scenarios
gateway-failover, dfs-radar, dense-50, eud-no-igmp, degraded-not-dead.
*Why:* without HaLow the real bands can be simulated natively; Mininet-WiFi already has mobility/propagation models;
running the same patched module validates fast repair before hardware (M1).
Rejected: HaLow airtime emulation (rate-restricted 2.4 GHz radios or hwsim S1G) — no longer needed.
Consequences: V-SIM-1 closed, V-SIM-2 kept; T14 (EU HaLow duty cycle) removed; T22–T25 run in sim (radar injection
via hwsim); risk R13 (fidelity) unchanged.

**ADR-050 x86 RF bench (WPR) before the SoM gate G1.** **[Amended by ADR-063, ADR-067]** Amends ADR-006.
Work package WPR runs right after the simulator core and before G1: 3–4 x86 mini PCs + AW7916 cards running the
same NixOS modules (`skein.platform = "x86-bench"`). Scope: mt76 soak on both bands, DFS on the tripod channel,
multicast with real ATAK/iTAK via phone USB-C Ethernet adapters, airtime, ER-SU, MTU, fast repair on air. Bench
hardware option is chosen later (`06-hardware.md`). G1 gains a hard criterion: the eval kit/SoM PCIe slot must
power the MT7916 (3.3 V, ≥ 3 A; V-HW-1).
*Why:* the radio questions (N1, N2, N4, N5) can be answered before and independently of SoM bring-up, on x86
hardware with mainline MT7916 support (mt7915e, since Linux 5.18).
Rejected (bench hosts): CNVi-only E-key slots (NUCs); 19 V thin clients (Wyse 5070, Futro S740); mSATA/USB-only
mPCIe boxes.
Consequences: new milestone MR before G1; WP4 ports WPR results to the SoM (one card instead of two radios);
REQ-PLT-05; V-HW-9 (mini PC slot power and fit); linux-firmware pinned.

**ADR-051 No OpenMANET compatibility; routing alternatives rejected.** **[Amended by ADR-137 (docs/adr): why the mesh is one IP link; more rejected L3 alternatives]**
No wire or mesh compatibility with OpenMANET; only ideas are reused.
Adopted lessons: beacon/peering/`mcast_rate` tuning; plink timeouts 255; RSSI threshold per band; fixed channels;
MTU discipline + MSS clamp; DSCP precedence per hop; always-open capture + TX gate; FEC loss adaptation;
videorate control loop + camera CoT format; radio marker suppression; external CoT + NMEA 4349; batman-driven
gateway selection; image naming board-chip-bus; release SHA256SUMS + BUILD_INFO + bench results; per-release
decision-vector tests.
Not adopted: OpenWrt, single-slot sysupgrade, alfred, flooding multicast, gossip-negotiated IPAM with reboots,
single multicast group for all TGs, browser PTT.
*Why:* OpenMANET is HaLow-centric (OpenWrt 24.10 + `openmanetd`, Pi/CM4 + Morse MM6108/MM8108, ~2 maintainers,
deployments ≤ ~6 nodes); Skein's radio (ADR-037), multicast (ADR-042) and QoS (ADR-041) differ.
Rejected routing alternatives: Yggdrasil (no IPv4, no multicast, always encrypted, TCP per hop, RTT metric, alpha);
Babel (needs per-node subnets + nrlsmf for multicast; possible inter-cloud protocol if Skein ever exceeds ~50 nodes,
LibreMesh pattern); OLSRv2; BMX7; 802.11s HWMP (per-radio tables, no cross-band failover); cjdns; Reticulum.
Consequences: OpenMANET compatibility is permanently out of scope (ADR-054); risk N10 (OpenMANET converging on the
same design: Raven board CM4 + MM8108 + MT7915, MT7915 mesh in 1.9) → differentiate on reliability, rigour,
multicast, SDI and voice features.

**ADR-052 Targets: handheld runtime 6–8 h; ranges measured, no range target.** **[Amended by ADR-067]**
v2 handheld runtime target is 6–8 h (was 8–12 h). Ranges are measured and published per band, mounting class and
antenna; there is no hard range target (was 2–10 km). v2 antennas: 3 dual-band SMA (the AW7916 IPEX ports appear
shared by both bands — verify count, V-HW-8) + 1 GNSS SMA; no diplexers unless the card needs them.
*Why:* without HaLow, range is bounded by the EU EIRP limits per band and mounting (N3); the dual-band MT7916 draws
5–9 W (N6).
Rejected: the 2–10 km range target; the 8–12 h runtime target.
Consequences: REQ-NET-09, REQ-HW2-03, REQ-HW2-05; UC-2/UC-4 ranges become "measured"; elevated tripods and antenna
gain within the EIRP limit are the range levers.

**ADR-053 Reliability scope added to v1.** Hardware watchdog (systemd `RuntimeWatchdogSec`), factory reset,
power-pull torture test, MTU/MSS design note, early mt76 mesh soak tests.
*Why:* battery swap = reboot (REQ-HW2-04), so abrupt power loss is normal operation; known mt76 issues (firmware
timeouts mt76#690, ASPM panics mt76#886, beaconing #912; N1) need automatic recovery; MTU discipline is an
OpenMANET lesson (ADR-051) and the 1560 B mesh MTU on mt76 is unverified (V-NET-3).
Consequences: REQ-MGT-07, REQ-MGT-08, REQ-MGT-09, REQ-NET-12; T25 (MTU/MSS), T26 (power-pull, ≥ 50 cycles), T27
(watchdog recovery); WPR soak; N1 mitigations (pinned linux-firmware, `pcie_aspm=off`, watchdog + driver reload).

**ADR-054 Out of scope additions (permanent).** Amends ADR-033.
Added to the permanent out-of-scope list: HaLow / 802.11ah; OpenMANET compatibility (wire or mesh); encrypted
overlays (Yggdrasil, cjdns) on the RF links.
*Why:* ADR-037 (HaLow), ADR-051 (OpenMANET, overlay routing alternatives).
Consequences: `01-scope-requirements.md` §3.2 lists them; the full permanent list is ADR-033 + ADR-054.

## Revision 2.1 (2026-12-17)

Trigger: the EU 5 GHz rules were checked against the decision text — Commission Implementing Decision (EU) 2022/179
as amended by (EU) 2022/2307, Annex Tables 1–3 (https://eur-lex.europa.eu/eli/dec_impl/2022/2307/oj/eng) — and a
review of Revision 2 (routing, overhead, multicast, test rig, open items). Summary in `README.md` → "Revision
history". Where these ADRs conflict with older ADRs or with older text in the topic documents, these ADRs win.

**ADR-055 EU 5 GHz channel plan: one DFS mesh in 5470–5725 MHz for all ground nodes; `mounting` = `ground` | `uas`.** **[Amended by ADR-060: stock regdb, chan-seq-v1, RadarEvent; ADR-063: mesh-DFS patches; ADR-068: regulatory assumptions]**
Supersedes the mounting-class table of ADR-039 (amends ADR-039).
- All ground nodes — handheld, worn, tripod relay, and a portable node carried inside a vehicle — use **one** 5 GHz
  mesh in 5470–5725 MHz.
- Channel: a 40 MHz pair chosen uniformly at random per mesh from the allowed pairs, deterministically from a hash of
  the mesh ID (all nodes of a mesh pick the same pair; different meshes spread uniformly). Allowed pairs: 100+104,
  108+112, 132+136. Weather-radar pairs 116+120 and 124+128 (5600–5650 MHz, 10-min CAC) are excluded unless V-REG-14
  shows uniformity requires them. 5250–5350 MHz (indoor only) and 5150–5250 MHz are not used; 140+144 is not allowed
  (exceeds 5725 MHz).
- Max 27 dBm EIRP (500 mW: the 1 W limit minus 3 dB because Linux/mt76 has no TPC). The TX power formula of ADR-039
  is unchanged.
- DFS: every node is a DFS master (ad-hoc/mesh = master under EN 301 893): 60 s CAC at boot before `mesh5`
  transmits; in-service monitoring; on radar: vacate within 10 s, 30-min non-occupancy, the mesh moves to the next
  pair of the same per-mesh hashed sequence (deterministic, so nodes converge), using mesh channel-switch
  announcements if supported (V-NET-9); if no pair is available, `mesh5` goes down, `mesh24` keeps the mesh and the
  dashboard raises an alarm; return to the first pair after non-occupancy ends.
- `mounting` = `ground` | `uas`, default unset → must be chosen; while unset `mesh24` runs, `mesh5` is down and the
  dashboard shows a banner. `uas` (drone-mounted): `mesh5` off, `mesh24` only. There is no vehicle class: a vehicle
  carries a portable `ground` node in the cabin (user decision). Selection stays manual (ADR-026).
- `mesh24` unchanged: channels 1+5 HE40, 20 dBm EIRP, all nodes incl. `uas`.

*Why:* the decision text does not require different channels per mounting; the separate channels of ADR-039 only
came from maximising power per class. The EU text requires that "the DFS mechanism shall ensure that the
probability of selecting a given channel is the same for all available channels ... near-uniform spread of the
loading" — a hash of the mesh ID gives each mesh a uniformly chosen pair while all its nodes agree on it (V-REG-14).
UAS use is "not permitted" in 5470–5725 MHz. One mesh for all ground nodes removes the per-class 5 GHz islands and
the forced 2.4 GHz hops between them.
Rejected: the mounting-class plan of ADR-039 (handheld 36+40, vehicle SRD 149+153, tripod-only DFS, `mesh24`
bridging mounting classes, in-vehicle 40 mW rule); the fixed fallback order 100+104 → 132+136 (not uniform);
weather-radar pairs (subject to V-REG-14); 5150–5350 MHz; a vehicle class; the "drone = vehicle SRD" and
"switch to vehicle class" defaults (B12, B13; ADR-059).
Consequences: `mesh5` is unavailable for ≥ 60 s after every boot (`mesh24` carries the mesh meanwhile;
REQ-NET-11); radar events on moving nodes may cause channel moves (CEPT: DFS may be unreliable in motion) → risk N2;
the mesh-DFS wpa_supplicant patches (V-NET-9) are needed on all nodes in v1; interpretation risk whether a portable
DFS-master node inside a moving road vehicle counts as an "installation in road vehicles" (in 5470–5725 MHz only
allowed as a slave under a fixed master, ≤ 200 mW) → V-REG-15 (ask MIMIT), risk N12; V-REG-11 reworded (Italian
transposition of 2022/179 as amended by 2022/2307), V-REG-12 closed (SRD not used), V-REG-14 new; Nix assertions and
runtime validation (T8, T28) and the radar test T24 follow this plan. Mentions of mounting classes, tripod-only DFS,
vehicle 25 mW and class-crossing 2.4 GHz hops in ADR-037, ADR-038, ADR-045, ADR-050 and ADR-052 read accordingly.
(Resolved by ADR-060: v1 loads the stock upstream regdb; `skein-ism` dropped.)

**ADR-056 Fast repair = Part A only; control-overhead budget 10 % typical / 20 % dense.** Amends ADR-038, ADR-024.
- Part B of ADR-038 is dropped.
- Part A: route comparison uses router throughput = min(stored OGM path throughput, current link throughput of that
  neighbour), where the current link throughput is forced to 0 immediately when the neighbour is dead (cfg80211
  station gone / ELP returned −ENOENT, or no ELP received for 3 × `elp_interval`) — **not** the slow ELP EWMA. A
  flag set by the ELP worker carries "dead" into OGM processing. `orig_interval` 1000 ms, `elp_interval` 1000 ms.
  `skein-linkd` removing a peer makes the dead state visible at the next ELP run.
- REQ-NET-07 (now priority M): dead-link reroute p95 ≤ 1.5 s on dual-band paths (measured in T3/T12); degraded links
  switch at the next OGM from a better neighbour. If p95 > 1.5 s in T3, levers: lower `elp_interval` on `mesh5`,
  then `orig_interval` 500 ms (re-check T11).
- REQ-NET-06: control traffic ≤ 10 % airtime per band at typical density (≤ 8 nodes in mutual range) and ≤ 20 % in
  the dense case (20 nodes in range, 50 nodes total).

*Why:* in Part B, echoed OGMs from downstream neighbours can look like alternatives and create transient loops, and
batman V OGMs carry no previous-hop field to filter them. batman-adv's ELP EWMA takes many ELP intervals to fall, so
Part A must use an explicit dead flag. The dense-case networking estimate is 22–32 % airtime (estimate; ELP probes
and beacons dominate), so a flat 10 % budget is not credible at 20 nodes in range.
Rejected: Part B; the ELP throughput EWMA as the "current link throughput" (ADR-038 wording); a flat ≤ 10 % budget
for every density.
Consequences: ADR-038's Part B and its `skein-linkd` trigger no longer apply; the reroute target changes from < 1 s
to p95 ≤ 1.5 s; T11 must confirm the dense case, levers documented (adaptive ELP 2–3 s, `beacon_int` 1000 TU,
`max_peer_links` 8); corrected estimate: OGM airtime at 24 Mb/s ≈ 0.13 % per node (0.5 % corresponds to 6 Mb/s);
V-PAT-1 does not block WP2.10 (B24, ADR-059); the identified loop source of risk N5 is removed.

**ADR-057 Multicast to the EUD via static mdb entries; video in 4 × 188 B datagrams; flooding clarified.** **[Amended by ADR-064; ADR-171 (docs/adr): the order of batman's envelopes and the exact size limit]** Amends
ADR-042, ADR-045.
- `usb0` is **not** a permanent multicast-router port. Instead the bridge has permanent mdb entries on `usb0` for
  ATAK SA 239.2.3.1, GeoChat 224.10.10.1 and the node's primary + secondary talkgroup groups; video groups and other
  talkgroups follow EUD IGMP via snooping. Verify V-NET-11.
- Video MPEG-TS: 4 × 188 B per UDP datagram (752 B payload), so packets fit batman-adv's multicast packet type
  (1280 B incl. 6 B per destination) up to ~70 subscriber nodes → no flooding; ~6 % more header overhead.
- "No flood fallback" means no deliberate flooding policy. Residual flooding only for oversized EUD-originated
  packets (e.g. CoT > ~986 B at 50 nodes) — accepted, measured in T7.

*Why:* a permanent multicast-router port on `usb0` would make batman-adv request all routable multicast at every
node with an EUD. 7 × 188 B datagrams (1316 B) never fit the multicast packet type and would be flooded beyond 16
subscriber nodes (the open question in ADR-042).
Rejected: `usb0` as permanent multicast-router port (ADR-042); 7 × 188 B datagrams (ADR-045); a deliberate flooding
policy.
Consequences: REQ-NET-04, REQ-EUD-02, REQ-VID-03; V-NET-11 checks the static mdb entries + batman-adv MLA behaviour
on the x86 RF bench; T22: SA, GeoChat and the node's primary/secondary talkgroups reach an EUD that never sends IGMP,
video and other talkgroups need an EUD join; T7 measures residual flooding; risk N4.

**ADR-058 Conducted rig with diplexers.** **[Amended by ADR-060: cost estimate; ADR-067: port 3, attenuators]** Amends ADR-032.
Per node, 2 of the 3 card ports each go through a 2.4/5 GHz diplexer into two separate attenuator networks (one per
band); the 3rd port is terminated (50 Ω). About 12 diplexers (~1 dB loss, e.g. Compex SMA-DP class 0.9/1.3 dB or
WodaPlug DPX-2G5G) + a second attenuator network; ~EUR 600–1,000 extra (estimate).
*Why:* the AW7916 ports appear shared by both bands (V-HW-8), so per-band attenuation needs band separation at every
node port; AT-v1 fades the 5 GHz path alone (step 10).
Rejected: one attenuator network for both bands (cannot fade one band alone).
Consequences: rig BOM and budget in `06-hardware.md`; AT-v1 cables both bands through diplexers; ADR-052's "no
diplexers unless the card needs them" concerns the v2 carrier and is unchanged.

**ADR-059 Operational defaults (Rev 2.1 B-list).** **[Amended by ADR-060: B28 MAC coverage; ADR-063: B2, B26; ADR-064: B8, B9; ADR-065: B5–B7; ADR-085 (docs/adr): gateway clarification; ADR-211 (docs/adr): B2, mt76's hang sign as the kernel prints it]** Amends ADR-046 (gossip wire format, B28).
Accepted defaults that apply in all documents:

| B | Topic | Default |
|---|---|---|
| B1 | Gateway uplink health | carrier + DHCP lease + ping to 2 configurable targets every 5 s; 3 failures → withdraw gateway (`gw_mode` client), 3 successes → restore; default advertised bandwidth 10/10 Mbit/s (configurable) |
| B2 | Watchdog | `RuntimeWatchdogSec=30s`, `RebootWatchdogSec=10min`, per-service `WatchdogSec=10s`, `StartLimitBurst=5` in 60 s → reboot; radio firmware hang (no TX/RX progress on a band for 10 s while peers expected, or mt76 "message timeout" in the kernel log) → `skein-radiod` reloads mt7915e, max 3 reloads per 10 min, then reboot (`skein-linkd` detects, `skein-radiod` acts); T27 limits: service recovery ≤ 15 s, radio recovery ≤ 60 s, kernel hang → hardware reset ≤ 60 s |
| B3 | Factory reset | triggers: dashboard, `skeinctl` (USB-C local access trusted), a "factory reset" boot-menu entry (systemd-boot) on evk/x86; v2 also volume knob pressed at power-on; wipes `/persist` and the containers partition, keeps both root slots |
| B4 | x86-bench node ID | hash of DMI product_uuid, fallback machine-id (persisted in `/persist`) **[Amended by ADR-079 (docs/adr): set at provisioning; `/etc/machine-id` only, as a suggestion]** |
| B5 | No callsign set | CoT callsign/display name `skein-N` |
| B6 | CoT format | TAK protobuf mesh format by default; per-node switch to XML |
| B7 | Camera markers | uid `SKEIN-<N>-CAM-HQ` / `SKEIN-<N>-CAM-LQ`, sent every 30 s and on change, stale 5 min |
| B8 | Video reports and probes | receiver reports: protobuf (`skein-proto`) with the gossip HMAC, UDP 5610 to the source; queue-delay probes: node-to-node echo on UDP 5611, 1 per second per subscriber node, delay computed at the source |
| B9 | Video ceiling | 0.35 × min subscriber path throughput **per source** (no further division; 2 sources → ≤ 0.7 total) |
| B10 | Weather-radar channels | never used (subject to V-REG-14) |
| B11 | Channel order | superseded by ADR-055 (the hashed per-mesh channel order is the channel plan itself) |
| B12 | Drone nodes | superseded: `uas` → `mesh5` off (ADR-055) |
| B13 | Vehicle class | superseded: no vehicle class (ADR-055) |
| B14 | Mounting unset | `mesh24` runs, `mesh5` down, dashboard banner |
| B15 | Antenna / feed | `antenna_gain_dbi` default 5 dBi (bundled antennas, verify); `feed_loss_db` default 0, capped at 3 dB |
| B16 | Failed regulatory validation | only the affected band goes down |
| B17 | Channel/width override | none per node in v1 |
| B18 | Regdomain | v1 IT only; other EU country codes later |
| B19 | REQ-NET-07 | priority M |
| B20 | Runtime power budget | 6–8 h on ~70 Wh → average ≤ 8.5 W; "moderate traffic" = 10 % PTT duty + PLI + 1 LQ video viewer + both bands active |
| B21 | UC-1 range | wording "measured" |
| B22 | Range measurements | v1: on the WPR and OTA bench (published); v2: field |
| B23 | M2 | "WP3–WP7 done on at least 2 kits" |
| B24 | V-PAT-1 | does not block WP2.10 (fast repair is not one of the patented mechanisms: overhearing-based link costing, overhearing shortcut advertisements, safe-sequence tags) |
| B25 | Verification items | V-HW-5 closed; new V-EUD-4 (iTAK accepts NMEA on UDP 4349), V-NET-13 (AC of batman-adv control frames on air) |
| B26 | HE ER-SU | exists only for 20 MHz → WPR.9 trial on 20 MHz channels; a 20 MHz long-link option is decided after WPR.9 |
| B27 | Ethernet | must-have at G1; the v2 carrier keeps a sealed Ethernet field connector (gateway WAN) plus debug |
| B28 | Gossip wire format | 4-byte raw prefix "SKG1" + protobuf Envelope {header fields…, bytes body, bytes mac}; HMAC-SHA256 (truncated 16 B) over the serialized body; key = HKDF-SHA256(ikm = mesh passphrase, salt = mesh ID, info = "skein-gossip-v1"); TalkerEvent = {tg, node_id, ssrc, state start \| stop, sent_at_ms} |
| B29 | Test thresholds | 72 h soak: no outage > 5 s, ≤ 1 peer drop per hour per link at stable attenuation, 0 kernel panics, 0 unrecovered firmware hangs; T2 baseline = the better single band; simulator path-loss exponent placeholders 3.0 (2.4 GHz) / 3.3 (5 GHz), shadowing 6/8 dB, calibrated by WPR |
| B30 | x86 bench after MR | stays as a regression rig |

Related clarifications:
- The weather-radar / 600 s CAC clause is removed everywhere (B10, V-REG-14).
- A gateway requires `bridgeEth0 = false` (Ethernet is the WAN).
- The merged GNSS/EUD position is owned by `skein-cotd` and published to `skein-gossipd`.
- `mesh24` is batman-adv's primary hard interface; if it goes down the originator MAC may change, so the gateway
  mapping decodes N from either the `mesh24` or the `mesh5` MAC (both encode N).
- `usb0` device-side MAC `02:73:00:NN:00:0E`; host-side (EUD) MAC globally administered as in ADR-029 (resolved by ADR-065:
  Microchip 24AA02E48 EUI-48 EEPROM).
- The pinned batman-adv release is chosen in WP0.2 (latest release at bootstrap).
- AW7916 2.4 GHz chain count: 2T2R (ADR-037).
- T20 in the simulator checks chrony peering only; offsets are measured on the bench.

*Why:* these questions were left open in Revision 2; fixed defaults let implementation start, and each value can be
changed by a later ADR.
Rejected: leaving them open until implementation.
Consequences: ADR-046's envelope (magic "SKG" and version as fields; HKDF without salt) is replaced by B28; ADR-053's
watchdog and factory reset get concrete values (B2, B3); ADR-043 gets uplink health checks and a default bandwidth
(B1); the open points these defaults answer are resolved in the topic documents.

**ADR-060 Final Rev 2.1 consistency resolutions.** **[Amended by ADR-067: item 7; ADR-068: item 5; ADR-078 (docs/adr): item 3 made exact; open items closed by ADR-064, ADR-065, ADR-068, ADR-069]** Amends ADR-055, ADR-058, ADR-059 (B28).
1. **Regulatory database: v1 loads the stock upstream `wireless-regdb`** (country `IT`). Its IT entry already allows
   everything Skein v1 uses (2400–2483.5 MHz at 20 dBm; 5470–5725 MHz at 27 dBm with DFS). The custom signed variant
   `skein-ism` is dropped (its only purpose was outdoor 5150–5250 MHz, no longer used); a custom signed `skein-ham`
   variant is needed only in L5. Runtime regdb switching (V-REG-4) therefore moves to L5.
2. **Gossip MAC covers the whole packet**: HMAC-SHA256 (truncated 16 B) over the `SKG1` prefix + the serialized
   Envelope with the `mac` field empty (header fields node_id, boot_id, seq, sent_at_ms, callsign and the body are all
   authenticated). Replay protection: per sender, packets with (boot_id, seq) not newer than the last accepted are
   dropped. Supersedes the "over the body" wording of B28.
3. **DFS pair sequence algorithm `chan-seq-v1`** (frozen; changing it requires a new algorithm ID announced in gossip):
   seed = SHA-256("skein-chan-v1" ‖ mesh ID); sequence = Fisher–Yates shuffle of `allowedPairs` in canonical order
   (100+104, 108+112, 132+136) driven by a ChaCha20 RNG seeded with the 32-byte seed. The first entry is the operating
   pair; later entries are radar move targets. Every pair is equally likely to be first across meshes (V-REG-14).
4. **Following a radar move**: the node that detects radar (a) sends a mesh channel-switch announcement if supported
   (V-NET-9) and (b) immediately sends a gossip `RadarEvent {pair, next_pair, sent_at_ms}` over `mesh24`. Every node
   receiving it moves `mesh5` to `next_pair` (CAC 60 s). Safety net: a node with no `mesh5` peers for 30 s while gossip
   shows its neighbours on a different pair follows the announced current pair.
5. **N12 rating** until V-REG-15 is answered: Impact H, Likelihood M.
6. **feed_loss_db**: values above 3 dB are clamped to 3 dB (not rejected).
7. **Conducted-rig cost corrected**: ~12 diplexers (~EUR 30–60 each) plus a second attenuator network. With
   programmable attenuators on both networks (8–12 more units) the extra cost is ~EUR 3,000–8,000 (estimate); a cheaper
   variant uses manual step attenuators on the 2.4 GHz network (~EUR 1,000 extra) and keeps programmable attenuators
   for scripted 5 GHz fades. The diplexer decision (ADR-058) stands; the attenuator split is decided at WP8.1.
Remaining open items (accepted as open): `ham-us`/`fcc` L5 values; nftables hook for container CS1 marking (WP2.2);
mDNS airtime (T11); EUD-side `usb0` MAC source (V-EUD-2); LQ scaling method (R4).

## Revision 2.2 (2026-12-17)

Trigger: a question round with the owner plus desk research (kernel.org/git.kernel.org source, FCC filings, vendor
datasheets, App Store, ATAK/iTAK docs, EU decision texts). Summary in `README.md` → "Revision history". Where these
ADRs conflict with older ADRs or with older text in the topic documents, these ADRs win.

**ADR-061 Wi-Fi card choice deferred to WPR.1; AW7916 stays the provisional reference.** Amends ADR-037.
- Finding: the AsiaRF AW7916-NPD/AED FCC grant (FCC ID TKZAW7916-NPD; AED added 2024-12-25) covers only 2412–2462,
  5180–5240, 5745–5825 and 5845–5885 MHz (+ 6 GHz indoor client) — no 5250–5725 MHz, i.e. no certified DFS
  operation. No public EU DoC, EN 301 893 or EN 300 328 v2.2.2 report. Max certified antenna gain 5 dBi (dipole).
- Candidates (decision at WPR.1; owner: "decide later"):

| Card | Chip / driver | Certification | Power | Notes |
|---|---|---|---|---|
| AsiaRF AW7916-NPD/AED | MT7916, mt76 `mt7915e` | FCC grant without DFS bands (above) | ~9–10 W max | most mature mesh driver; provisional reference |
| AsiaRF AW7990-NPD/AED | MT7990 + MT7976CN, mt76 `mt7996` (Wi-Fi 7) | FCC TKZAW7990-AED (2026-03-20) includes 5260–5320 and 5500–5720 MHz with DFS reports | 8.7 W typical, 13.6 W max (~4 A at 3.3 V) | ~US$48; firmware in linux-firmware unconfirmed; 3 IPEX |
| Compex WLE7002E25 (mPCIe; WLTE7002E25 = M.2 3052) | QCN6224/QCN9274, `ath12k` | FCC TK4WLE7002E25 with a "Master DFS" test report | 8 W max | 2 U.FL (dual-band); needs Compex-only board.bin/regdb.bin; little ath12k mesh field history; ~EUR 82 at Techship (EU stock) |

- Procedure: request the signed EU DoC + EN 301 893 (master DFS) + EN 300 328 v2.2.2 reports from AsiaRF (AW7916,
  AW7990) and Compex (WLE7002E25) (V-HW-11); bench AW7916 and AW7990 in WPR (power, mesh stability, DFS); choose at
  WPR.1. Until then the AW7916 is the provisional reference for software development; the software is
  driver-agnostic (ADR-063).
- mt76 implements radar detection for MT7915/MT7916 in mainline; wpa_supplicant mesh does a normal CAC (no
  background/zero-wait DFS for mesh).

*Why:* v1's `mesh5` runs only on DFS channels (ADR-055), but the reference card has no certified DFS operation and no
public EU test reports; the alternatives have FCC DFS reports but newer drivers (mt7996, ath12k) or higher power.
Rejected: Wallys DR7915/7916 (no FCC grant); the AW7915 family (no DFS bands); single-band QCA cards.
Consequences: "MT7916"/"AW7916" in older ADRs and documents reads "the chosen card (provisionally AW7916)"; ADR-037's
"may serve zero-wait DFS" does not apply to mesh; V-REG-8 and V-REG-13 merge into V-HW-11; risk N13 (H/M); WPR.1
decides the card (ADR-069).

**ADR-062 Kernel = latest stable mainline, pinned per Skein release.** **[Amended by ADR-082 (docs/adr): stock kernel with checked config fragments, series pin]** Amends ADR-011 (supersedes its LTS choice).
- Track the latest stable mainline kernel; pin it per Skein release; bump at each mainline release; CI builds the
  next kernel early.
- NixOS 26.11 "Zokor" (branch `nixos-26.11`; `linuxPackages_latest` = 7.3 at time of writing; supported to
  2027-06-30; 26.05 ends 2026-12-31).

*Why:* wave5 packed 4:2:2 input (UYVY/YUYV) from 7.2, TI CSI-RX multistream from 7.2, BeagleY-AI camera overlays
from 7.3 and the J722S GPU node in master; LTS 6.18 lacks them.
Rejected: the latest LTS kernel (6.18, ADR-011).
Consequences: out-of-tree batman-adv (+ fast-repair patch), the wpa_supplicant patches (ADR-063) and the Wave5
firmware (`cnm/wave521c_k3_codec_fw.bin`) must keep up with every bump; risk N17 (kernel churn, M/M); V-PLT-1 and
V-PLT-2 closed, V-PLT-6 new (J722S camera + wave5 on the latest kernel on the chosen kit); WP0.2 sets the kernel
policy together with the batman-adv release pin.

**ADR-063 Wi-Fi stack details.** **[Amended by ADR-084 (docs/adr): wpa_supplicant 2.12.2, patch set with sources, `country` and `fixed_freq=1` in the config; ADR-087 (docs/adr): Skein's patches to the wmediumd fork; ADR-185 (docs/adr): the hwsim quirk module for the simulator; ADR-210 (docs/adr): `mesh_nolearn` and the coverage class over nl80211, as actions of radiod's plan]** Amends ADR-040, ADR-048, ADR-055.
- `mesh_nolearn` is upstream (`NL80211_MESHCONF_NOLEARN`, Linux ≥ 5.9) but wpa_supplicant does not set it →
  `skein-radiod` runs `iw dev <if> set mesh_param mesh_nolearn 1` after the join (with `mesh_fwding=0`).
- wpa_supplicant 2.12 (nixpkgs) + OpenWrt hostapd patches: 010 (mesh: allow DFS channels), 011 (mesh: deterministic
  channel on channel switch), 012 (nl80211: set HANDLE_DFS for mesh channel switch), 464 (fix mesh OBSS check), 301
  (mesh noscan). Without 010/011/012 a radar hit can split the mesh. 301 forces 2.4 GHz HE40 (owner decision: force
  HE40, ignore the 20/40 coexistence fallback) → V-NET-14.
- Coverage class (`iw phy set distance`) is supported on mt7915e but applies to both bands of the card (the max of
  the two); only ACK/CCA timeouts change → one value per node, the max of the two band settings.
- TX power semantics confirmed: the configured value is the total across chains (mt76 subtracts the path delta); set
  txpower = EIRP limit − antenna gain (+ feed loss); beamforming off on mesh.
- AQL + airtime fairness are active by default on mt7915e.
- Driver independence: `skein-radiod` and `skein-linkd` use nl80211/cfg80211 only; driver-specific behaviour
  (firmware-hang detection, driver reload, coverage-class quirks, debugfs) lives in per-driver quirk modules
  (mt7915e, mt7996e, ath12k).
- HE ER-SU dropped from v1 (only via debugfs `fixed_rate` per peer, which disables rate adaptation; 20 MHz only); the
  WPR.9 trial is removed; later research.
- Simulator: package the Mininet-WiFi wmediumd fork (ramonfontes/wmediumd, branch `mininet-wifi`; wserver socket
  SNR_UPDATE/ERRPROB_UPDATE/POSITION_UPDATE…); upstream wmediumd has no runtime link updates. mac80211_hwsim radar
  simulation via debugfs `dfs_simulate_radar` requires hwsim default `channels=1` (no channel contexts); hostap's
  `test_mesh_peer_connected_dfs` is a reference.

*Why:* the source findings above answer the open stack questions; without patches 010/011/012 a radar hit can split
the mesh; the Wi-Fi card is decided only at WPR.1 (ADR-061), so the core daemons must not depend on one driver.
Rejected: relying on wpa_supplicant for `mesh_nolearn`; per-band distance values (the card applies one); the 20/40
coexistence fallback on 2.4 GHz; HE ER-SU in v1; upstream wmediumd; driver-specific code in the core daemons.
Consequences: V-NET-2, V-NET-5, V-NET-10, V-NET-12, V-REG-10 and V-SIM-2 closed; V-NET-9 kept (patches identified;
verify on WPR); V-NET-14 new; ADR-040's per-band distance values (`mesh24` 5000 m, `mesh5` 3000 m) become one value
per node (5000 m in `etsi`); ADR-055's mesh channel switch relies on patches 010/011/012; B2's "reloads mt7915e" is
done by the driver's quirk module; B26 (WPR.9 trial, 20 MHz long-link option) is dropped; WP1 packages the wmediumd
fork (hwsim radar with `channels=1`); WP2.2 adds `mesh_nolearn`, the patches and the quirk modules.

**ADR-064 Video v1: fixed bitrate ladder + per-viewer rendition selection via node-local RTSP.** Amends ADR-045,
ADR-057, ADR-059 (B8, B9).
- Mainline wave5 cannot change the bitrate or force a keyframe at runtime (bitrate read only at STREAMON; no
  FORCE_KEY_FRAME control) → v1 uses a fixed ladder. Porting TI's out-of-tree patches (OPT_CHANGE_PARAM bitrate +
  force key frame) is a later task; the adaptive encoder loop returns with it.
- Ladder: HQ per source setting, default 1080p30 @ 3 Mb/s (option 720p60 @ 3 Mb/s); LQ 640×360 @ 15 fps @ 0.5 Mb/s
  (exact 3:1 from 1080p); GOP 1 s for both; H.264 only. Unchanged: MPEG-TS in 4 × 188 B datagrams over mesh
  multicast; max 2 sources per mesh.
- LQ scaling on the CPU (libyuv NEON: UYVY → I420 + downscale) in v1; a hardware scaler only when a
  mainline-compatible path exists (TI VPAC MSC is reachable only via TIOVX vendor firmware + an out-of-tree kernel
  patch; or an open-FPGA scaler, e.g. Antmicro's CrossLink-NX Video Converter).
- Wave5 on the latest kernel accepts UYVY directly (zero-copy HQ); W5_ENC_RAW_STEP_HEIGHT = 16 → 1080 rounds to
  1088: capture buffers ≥ 3840 × 1088 bytes, crop 1080 via S_SELECTION.
- Per-viewer selection: every node runs MediaMTX as RTSP server on the anycast service IP (ADR-065). When its EUD
  opens `rtsp://10.73.255.254:8554/skein-<S>`, the node joins the HQ multicast group of source S if the batman-adv
  path throughput to S is ≥ 1.5 × HQ bitrate for 10 s, else the LQ group; it switches at keyframes with hysteresis.
- One "auto" ATAK/iTAK video entry per source: camera marker `b-m-p-s-p-loc` whose `__video` URL is the RTSP URL
  above (valid on every node because the anycast IP is node-local).
- Video multicast groups are joined by the viewer node's MediaMTX, not by EUD IGMP over USB.
- RTSP for both ATAK and iTAK (iTAK plays only RTSP/RTSPS/RTMPS, no UDP multicast).

*Why:* the encoder cannot adapt at runtime on mainline, so the rendition choice moves to the viewer's node, which
knows its path throughput to the source; iTAK cannot play UDP multicast; one RTSP URL valid on every node keeps the
EUD configuration identical everywhere.
Rejected: the adaptive encoder loop in v1 (needs out-of-tree wave5 patches; later); two ATAK entries per source
(ADR-045); source-side receiver reports (UDP 5610) and queue-delay probes (UDP 5611) in v1 (may return with the
adaptive encoder); UDP multicast entries and the unicast UDP relay to the EUD (V-VID-5); TI VPAC MSC scaling in v1.
Consequences: REQ-VID-03/04/05/09 rewritten; ADR-045's feedback loop, B8 and B9 do not apply in v1; ADR-047's two
camera markers per source and B7's HQ/LQ uids become one camera marker per source (uid `SKEIN-<N>-CAM`, ADR-070); EUD IGMP for video (ADR-057) is no longer needed; V-VID-1, V-VID-4 (→ fixed ladder; patch later) and V-VID-5
closed, V-VID-2/V-VID-3 reworded for RTSP, V-VID-6 new; T29 reworked as the video selection-logic test (HQ/LQ
selection rule, ADR-070 D1); risk N16 (L/H), R4 updated (LQ on CPU; 1088 alignment); the reuse map (ADR-048) gains MediaMTX and
libyuv; later task "port TI wave5 runtime bitrate/force-IDR patches → adaptive encoder".

**ADR-065 EUD node-local services on an anycast service IP.** Amends ADR-029, ADR-036, ADR-047, ADR-059 (B5–B7).
- Every node serves its own EUD at `10.73.255.254`, configured on `br0` of every node; ARP and IP for it are dropped
  on `bat0` by the nftables bridge filter, so it never crosses the mesh. Phones are configured once with the same
  addresses on every node.

| Service | Port | Notes |
|---|---|---|
| RTSP (MediaMTX) | 8554 | video (ADR-064) |
| CoT TCP streaming | 8087 | plain TCP; bridges mesh SA 239.2.3.1:6969 and GeoChat 224.10.10.1:17012 ↔ TCP clients; the client's own CoT is republished to the mesh multicast groups; no echo back to the sender |
| NTP | 123 | |
| Dashboard | 80 | |
| Mumble (umurmur) | 64738 | |

- iTAK always uses the CoT TCP endpoint (configured as a TAK server `10.73.255.254:8087` TCP); no dependence on iOS
  multicast over USB or the iOS multicast entitlement. Android ATAK: SA via multicast (static mdb entries on `usb0`,
  ADR-057); the TCP endpoint is also available.
- iPhone voice in v1 via the App Store app "Mumble (new)" (developer RubyCore / 佳欣 郑; v1.5.2, 2026-12-03; iOS 18+;
  single developer); backup "Wumble – Mumble" (iOS 26.5+). The official Mumble iOS app is unmaintained since 2017.
  → iPhone minimum iOS 18.
- Android: voice = ATAK Vx (RTP multicast); Mumla best-effort. Operating procedure: **mobile data OFF** while using
  Skein (Android keeps the USB Ethernet link as a non-default network; unicast to node-local services — RTSP video,
  dashboard, Mumla — needs it) → V-EUD-5.
- NMEA: GGA + RMC ≥ 1 Hz with current UTC to the Android EUD on UDP 4349 (ATAK Network GPS, default port 4349,
  confirmed). iTAK has no external/network GPS input → iPhones use their own GPS; the radio's position reaches them
  via radio PLI.
- USB gadget: NCM in configuration 1 + ECM fallback (iOS accepts NCM; ECM reported working on iPhone 15 Pro);
  configuration attributes self-powered (`bmAttributes` 0xC0); DHCP without options 3 (router) and 6 (DNS) unless the
  EUD default-route toggle is on (then option 3 only).
- Host-side MAC (the MAC the phone sees, configfs `host_addr`) must be globally administered (U/L and I/G bits
  clear): Linux usbnet names cdc_ether/cdc_ncm links `usb%d` when the MAC is locally administered, and Android 13/14
  EthernetTracker only manages `eth\d` (Android 15: `(usb|eth)\d+`, OEM-dependent). Source: Microchip 24AA02E48
  EUI-48 EEPROM (factory-programmed unique MAC) — a small I²C breakout on v1 eval kits, on-board on the v2 carrier.
  Device-side MAC stays `02:73:00:NN:00:0E`.

*Why:* one phone configuration works on every node; iTAK would otherwise depend on multicast over USB and the iOS
multicast entitlement, and it has neither UDP-multicast video nor external GPS input; Android sends unicast over the
USB link only when mobile data is off; the official Mumble iOS app is unmaintained.
Rejected: iTAK SA via multicast over USB; iPhone = SA + video only (ADR-044 fallback); the official Mumble iOS app; a
locally administered host-side MAC; DHCP router/DNS options by default.
Consequences: REQ-EUD-01/02, REQ-SA-01/02/04, REQ-PTT-04; V-EUD-2, V-EUD-3, V-EUD-4 closed; V-EUD-1 kept (iOS NCM/ECM
on our gadget); V-EUD-5, V-EUD-6 new; risks N14 (M/H), N15 (M/M); R10, R11 updated; ADR-044's WP6.4 decision is made
(iPhone voice via "Mumble (new)"); ADR-059's "open: exact source of the host-side MAC" is resolved; WP2.6 adds the CoT
TCP endpoint, WP7.1 the 24AA02E48 breakout, NCM + ECM and the self-powered descriptor, WP7.4 the EUD guide (Android
mobile data off; iTAK TAK-server setting `10.73.255.254:8087`; ATAK Network GPS 4349).

**ADR-066 Audio interface = NATO 6-pin.** Amends ADR-008; supersedes the Nexus TJT-120 jack of REQ-HW2-05/07.
- The TP-120 headset plug is U-174/U: 4 contacts (mic high/low, earphone high/low), no PTT; wiring variants exist
  (NATO/aviation vs Amphenol vs Peltor) → jumper-selectable.
- Radio/adapter side: NATO 6-pin audio receptacle (panel U-283/U class) accepting U-329/U (6-pin) and U-229/U (5-pin)
  accessory plugs, as on AN/PRC-148/152. Pinout: A ground, B speaker, C PTT (to ground), D mic; E/F non-standard.
- Headsets connect through an in-line PTT (e.g. U-94/A passive, wired for ~150 Ω dynamic NATO mics; or the powered
  DISCO32 Constant Able NATO with auto dynamic/electret sensing, which needs accessory voltage ≥ 3.3 V).
- Electrical: mic input for low-impedance dynamic mics (5–150 Ω, 50–107 µV class), no DC bias, 40–60 dB low-noise
  preamp; earphone drive 10 Ω–1 kΩ; 3.3 V current-limited accessory power on the pin used by the PRC-152 (E or F —
  verify, V-HW-10), switchable in the dashboard.
- v1: adapter board = CM108-class USB audio + preamp + earphone amp + NATO 6-pin receptacle; PTT (pin C) → CM108 GPIO
  (or SoC GPIO). v2: the same front end with the I2S codec.

*Why:* the TP-120 plug has no PTT contact and its wiring varies, while the NATO 6-pin interface of the PRC-148/152
defines a PTT pin and accepts standard in-line PTTs and accessories.
Rejected: the Nexus TJT-120 jack (REQ-HW2-05); mic bias options on the radio (REQ-HW2-07); electret mics are served by
a powered in-line PTT instead.
Consequences: REQ-PTT-03, REQ-HW2-05, REQ-HW2-07; ADR-044's headset line reads accordingly; V-HW-4 closed (pinout
known); V-HW-10 new; WP6.1 builds the adapter (preamp, earphone amp, accessory power, jumper-selectable U-174 wiring)
and buys an in-line PTT (U-94/A or Constant Able NATO); AT-v1 node B uses the in-line PTT.

**ADR-067 Hardware findings and choices.** Amends ADR-052, ADR-058, ADR-060 (item 7) and the G1 criterion of
ADR-050.
- AW7916 ports confirmed (FCC report): 3 IPEX; ports 1 and 2 carry 2.4/5/6 GHz (2.4 GHz 2T2R on ports 1–2; 5 GHz TX
  on ports 1–2); port 3 is 5/6 GHz RX only ("DFS RX and MRC"). AED is M.2 3052 (30 × 52 mm). Connector likely
  MHF1/U.FL (verify by eye). v2 antennas: 2 dual-band SMA (ports 1–2) + 1 SMA for port 3 (5 GHz RX; a dual-band
  antenna is acceptable) + 1 GNSS SMA.
- Conducted rig: diplexers on ports 1–2 (2 per node, ~12 total); port 3 connects directly to the 5 GHz network (no
  longer terminated); hobby-grade programmable attenuators (~EUR 150 each, USB, to 6 GHz) on both band networks
  (10–16 units ≈ EUR 1.5–2.5k; verify accuracy/isolation of cheap units on arrival).
- Eval kits: no candidate confirms ≥ 3 A at 3.3 V on its card slot (TQ MBa67xx mPCIe: 1.1 A max; PHYTEC/Ezurio not
  published) → the card is powered through an externally powered mini-PCIe/M.2 riser. The G1 criterion becomes
  "PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot (power via riser acceptable)". PHYTEC phyBOARD: mini-PCIe
  X17 is wired to PCIe Gen3 (use the NPD there); its M.2 slot is SDIO/USB only.
- GNSS: u-blox NEO-F10T on ArduSimple simpleGNSS Timing (~EUR 149, PPS 10 ns, SMA, CE docs) on bench nodes; SparkFun
  NEO-F10N breakout (~EUR 40, PPS 30 ns) for cheap prototypes; active L1/L5 antenna (u-blox ANN-MB5 class); PPS is
  3.3 V → pps-gpio. GPS L5 is pre-operational (Galileo E5a / BeiDou B2a used).
- SDI bridge: output Würth 68715014522, 50-pin 0.5 mm FFC: two 4-lane CSI-2 ports (bitstreams drive one), one I2C
  bus, 3.3 V input. BeagleY-AI: Capable Robot 22→50-pin flex (CR7EWV, ~US$10) carries 2 lanes — enough for
  1080p30/720p60 at 594 Mb/s/lane. PHYTEC phyBOARD: phyCAM-M (30-pin Hirose) → custom adapter. Antmicro's GS2971A
  driver is out-of-tree and must be ported to UYVY8_1X16 media-bus codes (check chroma byte order). Bitstream rebuild
  needs Lattice Diamond 3.12 (proprietary, free licence); prebuilt bitstreams for 1080p60/1080p30/720p60 exist.
  Sourcing is decided at WP5.1 (owner: leave open): Capable Robot CR7XG9 (US$285, stock unverified) / PCBA from
  Antmicro files (~US$200–350/unit at 5–10 units) / Antmicro open-FPGA SDI-MIPI Video Converter (CrossLink-NX, DDR3L,
  fully open toolchain; candidate for a future hardware LQ scaler).
- v2 PRC-148/152 battery interface: reuse the community design — KiCad battery board
  (github.com/mattronix/battery-board, CERN-OHL-W-2.0: battery-side fuse; radio-side P-FET reverse polarity + 5 mΩ
  shunt + INA226) and the twist-lock mechanics from the OpenMANET enclosures repo (CC BY-NC 4.0 → ask the authors for
  a licence compatible with CERN-OHL-S; until granted, reference only).

*Why:* the FCC report settles the port map; no eval kit publishes ≥ 3 A at 3.3 V on its card slot; cheap
programmable attenuators make scripted fades on both bands affordable; reusing proven designs fits C-1 (no in-house
RF/PCB/mechanical expertise).
Rejected: terminating port 3 on the rig (ADR-058); the attenuator split options of ADR-060 item 7; slot power
"3.3 V ≥ 3 A" as a hard G1 criterion (ADR-050); 3 dual-band SMA on the v2 carrier (ADR-052).
Consequences: V-HW-1, V-HW-6, V-HW-8 closed; V-HW-3 kept, V-HW-7 decided at WP5.1; risks R7 (card power via riser)
and R23 (reuse community PRC design, licence request) updated; REQ-HW2-02, REQ-HW2-05; WP3 adds a powered riser for
the card; WP8 uses hobby-grade programmable attenuators on both bands with port 3 on the 5 GHz network; WP10 reuses
the PRC battery design (licence request) and gets the v2 antenna set (the v2 antenna/port count follows the card chosen
at WPR.1).

**ADR-068 Regulatory assumptions, conformity stance, L5 values, patents.** Amends ADR-033, ADR-039, ADR-055,
ADR-060.
- MIMIT is not consulted (owner: "assume everything is ok"). Recorded assumptions (they replace V-REG-11, V-REG-14,
  V-REG-15 and the MIMIT enquiry task):

| ID | Assumption |
|---|---|
| A-REG-1 | A portable DFS-master `ground` node carried inside a moving road vehicle is not an "installation in road vehicles" → allowed as `ground` (risk N12 accepted) |
| A-REG-2 | Hash-per-mesh uniform selection over 100+104 / 108+112 / 132+136 satisfies the EU uniform-probability / near-uniform-loading DFS rule |
| A-REG-3 | The weather-radar pairs 116+120 / 124+128 may be excluded |
| A-REG-4 | Italy's transposition (PNRF) matches EU 2022/179 as amended by 2022/2307 |

- EU RED conformity: there is no "modular approval" in the EU; whoever puts the final equipment into service is
  responsible (self-declaration under Annex II possible). Skein keeps conformity assessment out of scope permanently
  (ADR-033 reaffirmed); operators remain responsible.
- L5 profile values (close the open markers in `05-regulatory-profiles.md` §6):
  - `fcc`: `mesh24` ch 1+5 HE40; `mesh5` 149+153 (UNII-3, no DFS, any mounting incl. `uas`); 30 dBm conducted /
    36 dBm EIRP (6 dBi rule: above 6 dBi gain reduce conducted power 1 dB per dB); new profile field
    `maxConductedDbm`; formula `tx = min(request, card_max, maxConductedDbm, maxEirpDbm − antenna_gain + feed_loss)`;
    `gatewayAllowed = true`; stock US regdb; crypto on.
  - `ham-us`: `mesh24` = `fcc` values (ISM rules); `mesh5` 173+177 (5855–5895 MHz) via the custom signed `skein-ham`
    regdb (+ possible mt76 channel patch); power = card max (Part 97: minimum power necessary; no EIRP rule); DFS
    kept as a courtesy; no mounting rules; `uas` allowed (verify Part 97 airborne operation); crypto off; callsign
    ID; `gatewayAllowed = true` with the encrypted-traffic warning.
- Patents: US7839791 expires 2028-11-08 (fees fully paid), US8626948 (continuation) expires 2028-07-18; US only, no
  EP/WO family → no EU/Italian rights. US exposure until 2028 for overhearing-based link costing, overhearing
  shortcut advertisements and safe-sequence tags.

*Why:* owner decision not to ask MIMIT; the EU has no modular approval, so conformity of a self-built radio rests
with whoever puts it into service; desk research supplied the L5 values and the patent expiry dates.
Rejected: a MIMIT enquiry (V-REG-15, WP4.2); conformity assessment by the project.
Consequences: V-REG-11, V-REG-14, V-REG-15 closed (→ A-REG-1..4); V-PAT-1 closed; V-REG-4 and V-REG-9 stay for L5;
risks N9 (conformity out of scope; operator responsibility), N12 (A-REG-1 accepted; rating kept) and R16 (US only
until 2028) updated; REQ-REG-01, REQ-REG-03, REQ-REG-04; WP4.2 has no MIMIT enquiry; ADR-060's open item
"`ham-us`/`fcc` L5 values" is closed.

**ADR-069 Smaller closures.**
- Containers: bridged podman/netavark network by default; CS1 (bulk) marking by container subnet in the nftables
  forward hook (closes the open marker in `04-networking.md` §7).
- mDNS: kept across the mesh, rate-limited to 10/s per node; its airtime is measured in T11 (a test item, not an open
  question).
- Deferred decisions with decision points (owner): Wi-Fi card → WPR.1; x86 bench box → WPR.1; SDI bridge sourcing →
  WP5.1.

*Why:* these were the last open items of ADR-060 or owner decisions left for later; each now has a default or a
decision point.
Rejected: leaving them without a default or decision point.
Consequences: ADR-060's open items "nftables hook for container CS1 marking" and "mDNS airtime" are closed; its other
open items are answered by ADR-064 (LQ scaling method), ADR-065 (EUD-side `usb0` MAC source) and ADR-068 (L5
values); REQ-MGT-05; WPR.1 and WP5.1 carry the deferred decisions.
Remaining open items after Rev 2.2 (accepted as open): uid of the single camera marker per source (ADR-064); T29
rework for the fixed ladder and HQ/LQ selection (ADR-064); v2 antenna/port count if a card other than the AW7916 is
chosen (ADR-067); v2 slot current if the AW7990 is chosen (~4 A at 3.3 V max; ADR-061); redistribution terms of the
Compex-only board.bin/regdb.bin if the WLE7002E25 is chosen (ADR-061).

**ADR-070 Final Rev 2.2 defaults (D1–D8).** Amends ADR-064, ADR-065, ADR-066, ADR-069.
- **D1 HQ↔LQ selection (viewer node):** up to HQ when the batman path throughput to the source is ≥ 1.5 × HQ
  (4.5 Mb/s at 3 Mb/s HQ) for 10 s; down to LQ when it is < 1.2 × HQ (3.6 Mb/s) for 3 s or MPEG-TS continuity loss
  exceeds 2 % over 5 s; at least 10 s between switches; switches only at keyframes (GOP 1 s). Tested by T29/T32.
- **D2 Relay mechanism:** MediaMTX path `skein-<S>` uses `runOnDemand` to start `skein-videod relay <S>`, which joins
  the selected multicast group, switches at keyframes and publishes to the local MediaMTX over RTSP; it stops 10 s
  after the last reader leaves.
- **D3 Camera marker uid:** `SKEIN-<N>-CAM` (one "auto" marker per source; replaces `SKEIN-<N>-CAM-HQ`/`-LQ`).
- **D4 Accessory power (NATO 6-pin):** off by default, enabled per node in the dashboard; v1 adapter: CM108 GPIO2
  drives a current-limited load switch; v2: SoC GPIO.
- **D5 NMEA:** sent to whichever EUD is attached (iPhones ignore UDP 4349); no phone-type detection.
- **D6 No EUI-48 EEPROM fitted:** eudd falls back to the locally administered host MAC `02:73:00:NN:00:0F`; the
  dashboard warns "Android EUDs not supported on this node".
- **D7 T33 pass criterion:** HE40 kept for ≥ 24 h with ≥ 3 neighbouring 2.4 GHz networks present; `mesh24` peer
  losses within the T15 limits; effect on neighbours measured and recorded.
- **D8 Container network:** podman/netavark default subnet `10.88.0.0/16` per node, NATed behind the node's address;
  CS1 marking by that subnet.
Also closed in the final pass: AM67A watchdog = K3 RTI `rti_wdt` (mainline; verify on the kit); AW7916 price ≈ EUR 35;
AW7990 form factors (NPD mini-PCIe, AED M.2 A+E); new V-REG-16 (`ham-us` airborne operation, L5); card-dependent
details (antenna/port count, slot current, Compex blob terms, image chip suffix, rig port wiring, MT7990 firmware)
are settled by the card decision at WPR.1.
*Why:* owner accepted the proposed defaults in the Rev 2.2 question round.
Rejected: leaving them open until implementation.
Consequences: no "(open: …)" markers remain in the plan; all remaining uncertainty is in deferred decisions (card and
bench box at WPR.1, SDI sourcing at WP5.1), verification items (V-*) and recorded assumptions (A-REG-*).
