# Skein — Open MANET Radio

Status: **planning complete for v1 (Revision 2.2); implementation not started** (2026-12-17).
Owner: solo developer (full-time), open-sourced publicly on GitHub, contributions welcome later.

Skein is a fully open-source, MPU5-inspired MANET (mobile ad-hoc network) radio:
a self-forming, self-healing mesh that carries push-to-talk voice, video and situational awareness (ATAK/iTAK)
for teams of 10–50 nodes on foot, in vehicles and on elevated relays.

It is built from **one commercial off-the-shelf dual-band Wi-Fi card** (2.4 GHz + 5 GHz; chosen at WPR.1,
provisional reference AsiaRF AW7916 / MediaTek **MT7916**) whose two 802.11s mesh interfaces are bonded by
**batman-adv** (with one local "fast repair" patch) into one Layer-2 mesh, running on a **TI AM67A** compute module
with an **immutable NixOS** image (latest stable kernel) and **Rust** services.

> These documents are written so that someone with zero prior context can start working.
> They live in `docs/plan/` of the project repository.

---

## One-minute summary

| Topic | Decision |
|---|---|
| v1 definition | **ATAK end-to-end on evaluation kits**: PLI, GeoChat, PTT voice and SDI video (fixed HQ/LQ ladder, node-local RTSP) across a 6-node dual-band mesh, with Android (ATAK) and iPhone (iTAK, iOS 18+) EUDs over USB-C, Internet gateway with failover; `etsi` profile (one DFS 5 GHz mesh for all ground nodes; drone-mounted `uas` nodes 2.4 GHz only) |
| v2 definition | Custom carrier board (KiCad; 2 dual-band SMA + 1 SMA for card port 3 + GNSS SMA, card thermal design, NATO 6-pin audio) + handheld and vehicle/tripod enclosures + PRC-148/152 battery (reused community design; 8–28 V input) + **6–8 h** handheld runtime + USB-PD EUD charging + knobs/LED + I2S codec |
| Radio | **One dual-band Wi-Fi card per node, decided at WPR.1** (vendor EU DoC + EN 301 893 master-DFS reports, V-HW-11; bench power, mesh stability, DFS). Provisional reference **AsiaRF AW7916** (MT7916, mt76; its FCC grant has no DFS bands); alternatives AW7990 (MT7990, mt7996) and Compex WLE7002E25 (ath12k). Two 802.11s interfaces: `mesh24` (2.4 GHz, HE40 forced) and `mesh5` (5 GHz); software driver-agnostic (per-driver quirk modules). **No HaLow.** 6 GHz not used |
| Mesh | 802.11s (`mesh_fwding=0`, SAE CCMP-128 + PMF) underlay + batman-adv B.A.T.M.A.N. V with **one local batman-adv patch "fast repair"** (Part A only, not upstreamed; dead-link reroute p95 ≤ 1.5 s); `mesh24` is the primary hard interface; Rust `skein-linkd` for link control; control-traffic budget ≤ 10 % airtime per band typical / ≤ 20 % dense |
| Network | Flat IPv4 `10.73.0.0/16`, per-node DHCP for the local EUD, listener-aware multicast (no deliberate flooding; static bridge mdb entries deliver SA, GeoChat and the node's primary/secondary talkgroups to the EUD), QoS by DSCP class: voice (CS6) > SA (AF41) > video (CS3) / default > bulk (CS1) |
| Gateway | **In v1**: Ethernet uplink on any node, several gateways at once, batman-driven gateway selection, uplink health checks, failover ≤ 30 s, WAN input dropped; per-node "EUD default route" toggle (default off) |
| Voice | 16 talkgroups, dual-watch, RTP/Opus multicast on GStreamer (in-band FEC decoded), ATAK Vx compatible, Mumble (umurmur) per node; iPhone voice via "Mumble (new)" (iOS 18+), Android Mumla best-effort; headsets on a **NATO 6-pin** audio interface (Nexus TP-120 via an in-line PTT) |
| Video | 3G-SDI → H.264 (Wave5) → UDP MPEG-TS multicast (4 × 188 B datagrams); **fixed ladder** HQ 1080p30 @ 3 Mb/s (or 720p60) + LQ 640×360 @ 15 fps @ 0.5 Mb/s; the viewer's node picks HQ/LQ by path throughput and serves it as **node-local RTSP**; one "auto" ATAK/iTAK entry per source; adaptive encoder later |
| SA | Radio CoT marker (suppressed while an EUD is attached), camera markers, position sharing radio ↔ EUD (NMEA to Android only); iTAK via the node-local CoT TCP endpoint (:8087); own multicast gossip `skein-gossipd` with HMAC |
| Software | **Reuse-first**: proven components (wpa_supplicant, systemd-networkd, nftables, dnsmasq, GStreamer, MediaMTX, libyuv, umurmur, gpsd, chrony…); Rust services are thin glue |
| Compute | TI AM67A on a SoM; vendor chosen at decision gate **G1** (PHYTEC / TQ / Ezurio candidates); hard criterion: PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot (card power via an externally powered riser acceptable); Ethernet is a must-have |
| Bench before SoM | **x86 RF bench (WPR)**: 3–4 x86 mini PCs + candidate cards (AW7916, AW7990) running the same NixOS modules, done before G1; **WPR.1 decides the card and the bench box**; kept as a regression rig afterwards |
| OS | NixOS 26.11, **latest stable mainline kernel** (pinned per release, bumped at each mainline release), read-only root (erofs + dm-verity), A/B slots, updates via USB-C only; hardware watchdog, factory reset, power-pull robustness |
| Regions | v1: **`etsi` only** (EU, Italy reference, regdomain IT). Per-node `mounting` = `ground` / `uas`: **all ground nodes** (handheld, worn, tripod, portable node in a vehicle) share **one DFS 5 GHz mesh** in 5470–5725 MHz (40 MHz pair hashed from the mesh ID, ≤ 27 dBm EIRP, 60 s CAC); **`uas` (drone-mounted) = 2.4 GHz only**; regulatory assumptions A-REG-1..4 (no MIMIT enquiry); `fcc` and `ham-us` later (L5, values defined); `ham-it` dropped |
| Targets | Ranges are **measured and published** per band/mounting/antenna (v1 on the bench, v2 in the field; no hard range target); v2 handheld runtime 6–8 h (average ≤ 8.5 W) |
| Licenses | Software AGPL-3.0-or-later; kernel-related code GPL-2.0-only; hardware CERN-OHL-S-2.0; docs CC-BY-SA-4.0 |
| EUDs | One per radio over USB-C (NCM + ECM gadget; globally administered host MAC from a 24AA02E48 EEPROM): Android/ATAK (mobile data off) or iPhone/iTAK (**iOS 18+**). **EUD services are node-local on the anycast IP `10.73.255.254`** on every node (RTSP :8554, CoT TCP :8087, NTP, dashboard, Mumble), so phones are configured once |
| Out of scope (forever) | SDR/custom waveform, anti-jam/LPI/LPD, certified crypto/zeroize, Android runtime on the radio, regulatory certification / RED conformity assessment (operator responsibility), AV1, on-radio recording, supported on-radio TAK server, **HaLow/802.11ah**, **OpenMANET compatibility**, encrypted overlays (Yggdrasil, cjdns) on RF links |

---

## Document map (read in this order)

| # | File | What it answers |
|---|---|---|
| 1 | [01-scope-requirements.md](01-scope-requirements.md) | What are we building, what not, numbered requirements, milestone definitions, v1 acceptance test |
| 2 | [02-decisions.md](02-decisions.md) | Every architectural decision (ADR log) with rationale and rejected alternatives; Revision 2, 2.1 and 2.2 ADRs, operational defaults (ADR-059) |
| 3 | [03-architecture.md](03-architecture.md) | System and node architecture, data flows, component boundaries |
| 4 | [04-networking.md](04-networking.md) | Mesh design, how MPU5/Wave Relay does it, OpenMANET lessons, batman-adv config + fast-repair patch, 802.11s settings, QoS, multicast, gateway, address/port plan, link manager |
| 5 | [05-regulatory-profiles.md](05-regulatory-profiles.md) | `etsi` profile: `mounting` `ground` / `uas`, the DFS 5 GHz channel plan, TX power formula; later profiles (`fcc`, `ham-us`) |
| 6 | [06-hardware.md](06-hardware.md) | SoM decision gate, x86 RF bench, v1 bench BOM, test equipment, RF test rig, v2 carrier design |
| 7 | [07-software.md](07-software.md) | Repo layout, NixOS image, build/CI, reuse map, every service's spec, interfaces, coding conventions |
| 8 | [08-simulation-testing.md](08-simulation-testing.md) | 50-node simulator, test catalog, bench and field test procedures |
| 9 | [09-roadmap.md](09-roadmap.md) | Milestones, work packages, tasks with definitions of done, the first tasks to do |
| 10 | [10-risks-open-items.md](10-risks-open-items.md) | Risk register and the list of facts still to verify |
| 11 | [11-glossary-references.md](11-glossary-references.md) | Every acronym and the source links |
| 12 | [12-execution.md](12-execution.md) | Execution plan: working method, phases, milestones and the agent-ready backlog (S0–S10, A1–A7, H0–H10) |

---

## Where to start (new contributor)

1. Read this README, then `01`, `03`, `09` (≈ 1 hour).
2. Look up unknown terms in `11-glossary-references.md`.
3. Pick the first open task in `09-roadmap.md` → section "First tasks":
   - **WP0** (repository bootstrap) and **WP1** (simulator), then **WP2** (core services). These need **no hardware** —
     only an x86_64 Linux machine with KVM and Nix.
   - **WPR** (x86 RF bench: 3–4 x86 mini PCs + candidate cards AW7916/AW7990; WPR.1 decides the card and the bench
     box) starts after the simulator core and must finish before the SoM gate G1.
   - In parallel (long lead, independent): **WP3.1** SoM desk research and **WP8.1** test equipment/rig procurement.
4. Before starting any hardware-dependent task, check `10-risks-open-items.md` for related "verify" items.

## Conventions used in these documents

- **(verify)** marks a fact that has not been confirmed and must be checked before it is relied on.
- **(open: …)** marks a question the plan does not answer yet; it must be decided (usually by a new ADR) before the
  affected work starts.
- IDs: `REQ-*` requirements, `UC-*` use cases, `C-*` constraints, `ADR-*` decisions, `T*` tests, `WP*.n` tasks
  (`WPR` = x86 RF bench), `R*` risks (v0.1 register), `N*` risks (Revision 2 register), `V-*` verification items,
  `M*` milestones (`MR` = x86 RF bench done), `G*` decision gates, `L*` later phases, `B1`–`B30` Rev 2.1
  operational defaults (ADR-059), `A-REG-*` regulatory assumptions (ADR-068).
- "Node" = one radio. "EUD" = end-user device (phone running ATAK/iTAK). "Mesh" = all nodes sharing one batman-adv network.
- "Mounting" = per-node setting `ground` or `uas` (must be chosen; while unset `mesh5` stays down). In `etsi`, every
  `ground` node (handheld, worn, tripod relay, portable node carried in a vehicle cabin) joins the one DFS `mesh5`;
  `uas` (drone-mounted) nodes run `mesh24` only. There is no vehicle class (ADR-055).
- All numbers labelled "estimate" are back-of-envelope; the simulator and bench measurements replace them.

## Background

The project is a "simpler, open MPU5". The Persistent Systems MPU5 is a military MANET radio
(3x3 MIMO, 4–10 W, licensed L/S/C bands, proprietary Wave Relay routing, Android computer, SDI video, PTT).
Skein deliberately trades licensed spectrum and RF power for openness, using unlicensed bands (EU `etsi` in v1;
US and amateur profiles later) and a COTS dual-band Wi-Fi card, and tries to match Wave Relay's networking behaviour with
open components (see `04-networking.md` §1 for the analysis). OpenMANET, the closest open project, was analysed in
depth; Skein reuses its lessons but is not compatible with it (ADR-051).

## Revision history

| Version | Date | Summary |
|---|---|---|
| v0.1 | 2026-12-16 | Initial plan: HaLow (MM8108) + 5 GHz (MT7915/MT7916) bonded by stock batman-adv, four region profiles (`fcc`, `etsi`, `ham-us`, `ham-it`), no gateway in v1 |
| Revision 2 | 2026-12-16 | OpenMANET analysis + batman-adv source findings; decisions ADR-037 … ADR-054 in `02-decisions.md` |
| Rev 2.1 | 2026-12-17 | EU channel plan verified against 2022/179 as amended by 2022/2307; fast repair Part A only; overhead budget 10/20 %; static mdb for EUD multicast; 4x188 video datagrams; diplexer rig; operational defaults; decisions ADR-055 … ADR-059 |
| Rev 2.2 | 2026-12-17 | Owner question round + desk research: card decision deferred to WPR.1 (AW7916 lacks certified DFS); latest stable kernel; fixed video ladder + node-local RTSP; anycast EUD services, CoT TCP for iTAK, iPhone voice (iOS 18+); NATO 6-pin audio; regulatory assumptions A-REG-1..4; decisions ADR-061 … ADR-070 (ADR-070: final defaults D1–D8) |

Revision 2 in short:

- **Stock batman-adv fails over slowly**: it switches next hop only on OGM reception and needs up to 5 newer seqnos
  (`BATADV_OGM_MAX_ORIGDIFF`) to move to a worse neighbour, and its stored router throughput is stale → one local
  kernel patch "fast repair" (ADR-038).
- **The control-overhead model was incomplete**: 802.11s beacons, ELP unicast probes, peering frames and 3× wireless
  rebroadcast of flooded frames were missing → new 802.11s link settings (ADR-040) and a corrected T11.
- **HaLow removed**: EU HaLow mesh is practically unusable (2.8 % duty cycle applies to mesh points; Morse does not
  support mesh in the EU), plus Morse driver/USB/MTU issues → one MT7916 dual-band card (ADR-037).
- **QoS by DSCP classes**: batman re-derives skb priority from DSCP precedence at every relay hop → voice CS6
  (ADR-041).
- **Multicast**: batman's multicast packet type is limited to 1280 B and OpenMANET's flooding loses voice →
  listener-aware only, unicast copies for ≤ 16 subscribers, nodes subscribe ATAK/voice groups themselves (ADR-042).
- **EU 5 GHz rules depend on mounting** (handheld / tripod / vehicle) → v1 is `etsi` only with mounting classes;
  Italian amateur 5 GHz allocations have no 40 MHz channel → `ham-it` dropped; `fcc`/`ham-us` later (ADR-039).
  *(Mounting-class plan replaced in Rev 2.1, ADR-055.)*
- **Scope changes**: gateway pulled into v1 (ADR-043), reuse-first software (ADR-048), own gossip with HMAC instead
  of alfred (ADR-046), x86 RF bench before the SoM gate (ADR-050), reliability items (ADR-053), runtime target
  6–8 h and measured ranges (ADR-052).

Rev 2.1 in short:

- **EU 5 GHz plan checked against the decision text** (EU 2022/179 as amended by 2022/2307): different channels per
  mounting were not required, only a side effect of maximising power per class → all ground nodes share one DFS mesh
  in 5470–5725 MHz (40 MHz pair 100+104 / 108+112 / 132+136 chosen by a hash of the mesh ID for the required uniform
  channel spread; 27 dBm EIRP; 60 s CAC at boot; radar → whole mesh moves to the next hashed pair); UAS use is not
  permitted there → drone-mounted `uas` nodes are 2.4 GHz only; no vehicle class (ADR-055).
- **Fast repair Part A only**: Part B could create transient loops; a dead neighbour's link throughput is forced to 0
  at once; reroute p95 ≤ 1.5 s (now a must). Control-overhead budget ≤ 10 % typical / ≤ 20 % dense (ADR-056).
- **Multicast**: static bridge mdb entries on `usb0` instead of a multicast-router port; video in 4 × 188 B datagrams
  so it fits batman-adv's multicast packet type up to ~70 subscriber nodes (ADR-057).
- **Test rig** with 2.4/5 GHz diplexers for per-band attenuation (ADR-058); **operational defaults** B1–B30 replace
  most remaining open points (ADR-059).

Rev 2.2 in short:

- **Wi-Fi card decided at WPR.1**: the AW7916 FCC grant has no 5250–5725 MHz (no certified DFS) and no public EU test
  reports → vendor EU DoC + EN 301 893 master-DFS reports requested (V-HW-11), AW7916 and AW7990 benched, Compex
  WLE7002E25 as a third candidate; AW7916 stays the provisional reference and the software is driver-agnostic
  (ADR-061, ADR-063).
- **Kernel = latest stable mainline** (pinned per release; NixOS 26.11): wave5 UYVY input, CSI-RX multistream and
  BeagleY-AI camera overlays are not in LTS 6.18 (ADR-062).
- **Wi-Fi stack facts**: `mesh_nolearn` set via `iw`; OpenWrt mesh-DFS patches 010/011/012 (+ 464, 301 with forced
  2.4 GHz HE40); one coverage-class value per node; TX power is the total across chains; HE ER-SU dropped from v1;
  simulator uses the Mininet-WiFi wmediumd fork (ADR-063).
- **Video**: mainline wave5 cannot change bitrate or force keyframes at runtime → fixed ladder (HQ 1080p30 @ 3 Mb/s,
  LQ 640×360 @ 15 fps @ 0.5 Mb/s, LQ scaled by libyuv on the CPU); each viewer's node picks HQ/LQ by path throughput
  and serves one "auto" entry as node-local RTSP for ATAK and iTAK; receiver reports and probes dropped (ADR-064).
- **EUD services on the anycast IP `10.73.255.254`** on every node (RTSP, CoT TCP :8087, NTP, dashboard, Mumble);
  iTAK always uses CoT TCP; iPhone voice via "Mumble (new)" (iOS 18+); Android mobile data off; NMEA to Android only;
  NCM + ECM gadget with a globally administered host MAC from a 24AA02E48 EEPROM (ADR-065).
- **Audio = NATO 6-pin** (PRC-148/152 style, PTT on pin C): the TP-120's U-174/U plug has no PTT → in-line PTT;
  dynamic-mic preamp without bias, switchable 3.3 V accessory power (ADR-066).
- **Hardware**: AW7916 port map confirmed (port 3 = 5 GHz RX → v2 antennas 2 dual-band + port-3 + GNSS); eval-kit
  card power via a powered riser (new G1 criterion); hobby-grade attenuators on both rig bands; GNSS NEO-F10T/F10N;
  SDI bridge facts, sourcing at WP5.1; PRC battery reuses the community design (ADR-067).
- **Regulatory**: MIMIT not consulted → assumptions A-REG-1..4; RED conformity assessment permanently out of scope
  (operator responsibility); `fcc`/`ham-us` L5 values defined; Wave Relay patents US-only, expiring 2028 (ADR-068).
- **Smaller closures**: bridged podman network with CS1 marking by subnet; mDNS airtime measured in T11; deferred
  decisions (card, bench box → WPR.1; SDI sourcing → WP5.1) (ADR-069).

