# 03 — Architecture

## 1. System view

```
   EUD (ATAK/iTAK, Mumble)        EUD                   SDI camera                     Internet
        │ USB-C (Ethernet gadget)  │ USB-C                   │ 3G-SDI                      │ Ethernet = WAN
 ┌──────┴──────┐     mesh5    ┌────┴────────┐    mesh5   ┌───┴───────────┐      mesh5      ┌───┴────────────┐
 │   node 1    │══════════════│   node 2    │════════════│    node 3     │═════════════════│    node 4      │
 │   ground    │──────────────│   ground    │────────────│ground (tripod)│─────────────────│  ground, gw 1  │
 └─────╥┬──────┘    mesh24    └─────────────┘   mesh24   └───────┬───────┘     mesh24      └────────────────┘
  mesh5║│mesh24                                                  │ mesh24
 ┌─────╨┴──────┐                ┌─────────────┐                  │
 │   node 5    │     mesh24     │   node 6    │──────────────────┘
 │ ground, gw 2│────────────────│ uas (drone) │       mesh24
 │  in vehicle │                │ mesh24 only │
 └──────┬──────┘                └─────────────┘
        │ Ethernet = WAN
     Internet
                 \_____________ one batman-adv L2 mesh (bat0 over mesh24 + mesh5): 10.73.0.0/16 _____________/

 ─── mesh24: 2.4 GHz 802.11s, channels 1+5 HE40, every node incl. uas (batman primary interface)
 ═══ mesh5 : 5 GHz 802.11s, one DFS HE40 pair per mesh (hashed from the mesh ID, etsi), ground nodes only
```

- Every node is identical in software; form factors differ in enclosure, antennas, power and the `mounting`
  setting (`ground` | `uas`, ADR-055). All ground nodes — handheld, worn, tripod relay, and a portable node carried
  in a vehicle cabin (there is no vehicle class) — share one 5 GHz DFS mesh; `uas` (drone-mounted) nodes run
  `mesh24` only (`04-networking.md` §15).
- `mesh24` is common to every node; it carries the mesh while `mesh5` waits for its 60 s CAC after boot or after a
  radar move, and it is the only band of `uas` nodes.
- Every node forwards for the mesh at L2 (batman-adv; the mesh is one IP link, ADR-137) and routes IP only at its
  edges: its containers, NATed behind it (ADR-070 D8), and Internet traffic through a gateway (ADR-043). There is no
  master node and no server (DFS master is a regulatory role every ground node takes for itself). One dual-band
  Wi-Fi card per node carries both bands (ADR-037); the AsiaRF AW7916 (MT7916, mt76) is the provisional reference,
  the final card is chosen at WPR.1 (ADR-061). HaLow is not part of the project.
- **EUD services are node-local** (ADR-065): every node serves its own EUD on the anycast service IP
  `10.73.255.254` (RTSP video, CoT TCP, NTP, dashboard, Mumble), so a phone is configured once with the same
  addresses on every node; the address never crosses the mesh (`04-networking.md` §7).
- **Gateways (v1, ADR-043):** any node with an Ethernet uplink can be a gateway (Ethernet port = WAN). Several
  gateways may be active at once; batman-adv selects one per node (`04-networking.md` §11). The mesh works without
  any gateway.

## 2. Node hardware

### 2.1 v1 bench node (evaluation kit)

```
                     ┌───────────────────── AM67A eval kit (vendor TBD at G1) ──────────────────────┐
2 × dual-band ant. ──┤ PCIe x1 slot (mini-PCIe or M.2 A/E-key) ── externally powered riser ──       │
  (ports 1–2)        │   Wi-Fi card: provisional AsiaRF AW7916 (MT7916, mt76), chosen at WPR.1      │
port-3 antenna ──────┤   NPD: mini-PCIe · AED: M.2 A/E 3052 · port 3 = 5 GHz RX only                │
  (IPEX → SMA)       │   → mesh24 (2.4 GHz HE40) + mesh5 (5 GHz HE40), both in batman               │
GNSS antenna ────────┤ UART + PPS GPIO ── u-blox NEO-F10T (ArduSimple simpleGNSS Timing)            │
TP-120 headset ──────┤ USB host ── NATO 6-pin adapter: CM108-class USB audio + mic preamp +         │
  + in-line PTT      │   earphone amp; PTT (pin C) → CM108 GPIO                                     │
3G-SDI (HD-BNC) ─────┤ MIPI CSI-2 (FFC adapter) ── Antmicro SDI→CSI-2 bridge (SDI-source nodes)     │
EUD (USB-C) ─────────┤ USB-C DRP port in device (gadget) mode ── usb0                               │
                     │ I²C ── 24AA02E48 EUI-48 EEPROM breakout (host-side MAC of usb0)              │
LAN / WAN ───────────┤ Ethernet eth0: dev access, or WAN uplink when the node is a gateway          │
Debug ───────────────┤ UART / JTAG (XDS110 if present)                                              │
12 V bench PSU ──────┤ DC in                                                                        │
                     └──────────────────────────────────────────────────────────────────────────────┘
```

- **Wi-Fi card (ADR-061):** provisional reference AsiaRF AW7916 (MT7916, mt76 `mt7915e`); candidates AW7990
  (MT7990 + MT7976CN, mt76 `mt7996e`, Wi-Fi 7) and Compex WLE7002E25 (QCN6224/QCN9274, `ath12k`). The AW7916 FCC
  grant has no 5250–5725 MHz, i.e. no certified DFS operation (risk N13); the AW7990 and WLE7002E25 FCC filings
  include DFS test reports. Decision at WPR.1 after vendor EU DoC + EN 301 893 (master DFS) + EN 300 328 reports
  (V-HW-11) and a bench comparison of AW7916 and AW7990 (power, mesh stability, DFS). Software is driver-agnostic
  (§3, ADR-063).
- **AW7916 port map** (FCC report, ADR-067): 3 IPEX; ports 1–2 carry 2.4/5/6 GHz (2.4 GHz 2T2R, 5 GHz TX);
  port 3 is 5/6 GHz RX only ("DFS RX and MRC"). AED is M.2 3052 (30×52 mm); connector likely MHF1/U.FL
  (verify by eye). wpa_supplicant mesh does a normal CAC (no background/zero-wait DFS for mesh).
- **Card power:** no candidate kit confirms ≥ 3 A at 3.3 V on its card slot (TQ MBa67xx mini-PCIe: 1.1 A max;
  PHYTEC/Ezurio not published), so the card is powered through an externally powered mini-PCIe/M.2 riser. G1
  criterion: a PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot (power via riser acceptable). PHYTEC phyBOARD:
  mini-PCIe X17 is wired to PCIe Gen3 (NPD there); its M.2 slot is SDIO/USB only. Exact slot type and wiring are
  verified per kit at G1 (`06-hardware.md`).
- **Audio (ADR-066):** the TP-120 plug (U-174/U) has no PTT, so the headset connects through an in-line PTT
  (e.g. U-94/A, or a powered Constant Able NATO) to the adapter's NATO 6-pin receptacle (A ground, B speaker,
  C PTT to ground, D mic). The adapter has a 40–60 dB low-noise preamp for low-impedance dynamic mics (no DC bias),
  an earphone amp, jumper-selectable U-174 wiring and switchable 3.3 V current-limited accessory power (pin E or F:
  V-HW-10).
- **GNSS:** u-blox NEO-F10T on ArduSimple simpleGNSS Timing (PPS 10 ns) on bench nodes; SparkFun NEO-F10N
  breakout (PPS 30 ns) for cheap prototypes; active L1/L5 antenna; PPS is 3.3 V → `pps-gpio`.
- **EUD MAC:** a Microchip 24AA02E48 (factory-programmed EUI-48) on a small I²C breakout supplies the globally
  administered host-side MAC of `usb0` (§4, ADR-065).

### 2.2 x86-bench node (work package WPR)

Runs the same NixOS modules with `skein.platform = "x86-bench"` (ADR-050); used for the RF bench before the SoM gate.

```
                     ┌───────────── x86 mini PC (WPR option A/B/C, see 06-hardware.md) ─────────────┐
2 × dual-band ant. ──┤ M.2 E-key (PCIe) or mini-PCIe ── card under test (decision at WPR.1):        │
  + port-3 antenna   │   AW7916 (AED / NPD) or AW7990                                               │
                     │   → mesh24 + mesh5 (same modules, same patched batman-adv)                   │
Phone (EUD) ─────────┤ Ethernet port ◄── USB-C Ethernet adapter (RTL8153, PD pass-through)          │
                     │   bridged into br0 as the EUD port (takes the role of usb0)                  │
LAN / WAN ───────────┤ further Ethernet port, if the box has one: dev access or WAN uplink          │
12 V ────────────────┤ DC in: bench PSU, or field 12.8 V LiFePO4 + 12 V buck-boost                  │
                     └──────────────────────────────────────────────────────────────────────────────┘
```

- No SDI, headset or GNSS is needed for the WPR scope (card comparison AW7916 vs AW7990, mt76 soak on both
  bands, DFS on the `mesh5` pairs, real ATAK/iTAK over the EUD port, airtime, MTU, fast-repair on air); the
  corresponding services stay disabled.
- iPhone 15+ (iOS 17) and Android accept the RTL8153 adapter plug-and-play; the EUD port gets the same bridge-port
  settings and filters as `usb0` (static mdb entries, DSCP rewrite, DHCP scope).
- Node ID on x86-bench: set at provisioning; the dashboard suggests one from `/etc/machine-id` (persisted in
  `/persist`; ADR-079).
- Slot power and fit of the chosen mini PC: V-HW-9.

### 2.3 v2 node (custom carrier)

```
                ┌──────────────────────────── Skein carrier rev A ─────────────────────────────┐
2 × SMA ────────┤ M.2 A/E-key or mini-PCIe (PCIe x1, 3.3 V rail sized for the WPR.1 card):     │
(ports 1–2)     │   Wi-Fi card, thermal pad to enclosure → mesh24 + mesh5                      │
SMA port 3 ─────┤   port 3: 5 GHz RX only (dual-band antenna acceptable)                       │
SMA GNSS ───────┤ u-blox L1/L5 module ── UART + PPS                                            │
NATO 6-pin ─────┤ I2S codec + mic preamp + earphone amp; PTT GPIO; 3.3 V accessory power       │
HD-BNC 3G-SDI ──┤ GS2971A + CrossLink ── CSI-2 ──┐                                             │
USB-C (EUD) ────┤ USB2 device + PD controller ───┼── AM67A SoM                                 │
                │ 24AA02E48 EEPROM (EUD MAC) ────┤                                             │
Encoders/LED ───┤ GPIO / PWM ────────────────────┤                                             │
Ethernet ───────┤ CPSW ──────────────────────────┘  (dev access, or WAN uplink on gateways)    │
PRC-148/152 or ─┤ 8–28 V in: reverse + surge protection → INA2xx monitor → bucks;              │
vehicle 12/24 V │ buck-boost 5–20 V USB-PD source for EUD charging                             │
                └──────────────────────────────────────────────────────────────────────────────┘
```

- Antennas (ADR-067): 2 dual-band SMA (card ports 1–2) + 1 SMA for port 3 (5 GHz RX; a dual-band antenna is
  acceptable) + 1 GNSS SMA; no diplexers on the node (ADR-052).
- The Wi-Fi card dominates the power and thermal budget (AW7916 ≈ 9–10 W max, AW7990 13.6 W max ≈ 4 A at 3.3 V,
  WLE7002E25 8 W max; risk N6); handheld runtime target 6–8 h.
- Audio: same NATO 6-pin front end as v1 with the I2S codec (ADR-066). EUD MAC: 24AA02E48 on the carrier.
- PRC-148/152 battery interface reuses the community design (battery board: battery-side fuse; radio-side P-FET
  reverse polarity + 5 mΩ shunt + INA226; twist-lock mechanics reference only until a compatible licence is
  granted, ADR-067).

## 3. Node software stack

```
┌───────────────────────────────────────────────────────────────────────────────────────────────────┐
│ EUD-facing, on the node-local anycast service IP 10.73.255.254 (ADR-065): dashboard (http :80) ·  │
│             Mumble (umurmur :64738) · RTSP video (MediaMTX :8554) · CoT TCP (skein-cotd :8087) ·  │
│             NTP (chrony :123); also SA / GeoChat / PTT multicast · DHCP + DNS (dnsmasq) ·         │
│             NMEA to Android EUDs (UDP 4349)                                                       │
├───────────────────────────────────────────────────────────────────────────────────────────────────┤
│ Skein services (Rust; thin glue over reused components, ADR-048; nl80211/cfg80211 only, driver    │
│   specifics in per-driver quirk modules mt7915e / mt7996e / ath12k, ADR-063):                     │
│  skein-radiod     reconciler: profile + mounting → regdb/country, wpa_supplicant configs (mesh5   │
│                   DFS pair from the mesh-ID hash), mesh_nolearn, batman options, bridge (+ usb0   │
│                   mdb entries, anycast service IP), nftables (filters, DSCP rewrite, NAT), tc     │
│                   caps, dnsmasq, MTU; gateway uplink health + default route from batman's         │
│                   gateway selection; card driver reload (quirk module)                            │
│  skein-linkd      link telemetry, gray-zone control, fast-repair trigger, per-band health and     │
│                   firmware-hang detection (quirk module), path API, hints                         │
│  skein-gossipd    own multicast protobuf gossip with HMAC: node table, links, talkers, video      │
│  skein-pttd       talkgroups, dual-watch, floor control, headset, Mumble bridge (GStreamer)       │
│  skein-videod     source: SDI → Wave5 H.264 HQ + LQ (fixed ladder) → MPEG-TS multicast;           │
│                   viewer: HQ/LQ selection for the node-local MediaMTX RTSP relay (GStreamer)      │
│  skein-cotd       radio + camera CoT (TAK protobuf), CoT TCP endpoint :8087, EUD suppression,     │
│                   merged position, NMEA                                                           │
│  skein-eudd       USB gadget (NCM + ECM fallback; host MAC from 24AA02E48), EUD attach/lease      │
│                   state; (v2) USB-PD policy                                                       │
│  skein-dashboard  web UI (axum + askama + htmx), config editing, /metrics, update upload          │
│  skeinctl         CLI for all of the above                                                        │
│ Third-party: wpa_supplicant 2.12.2 (+ mesh patches, ADR-084) · batman-adv (pinned +               │
│   fast-repair patch) · batctl · systemd-networkd · nftables · tc · dnsmasq · umurmur · MediaMTX · │
│   GStreamer · libyuv · gpsd · chrony · prometheus-node-exporter (wifi collector) · podman ·       │
│   systemd-sysupdate                                                                               │
├───────────────────────────────────────────────────────────────────────────────────────────────────┤
│ Network: br0 ─┬─ bat0 (batman-adv BATMAN_V, fast_repair=1) ─┬─ mesh24 (2.4 GHz 802.11s, HE40,     │
│               │                                             │          PRIMARY hard interface)    │
│               │                                             └─ mesh5  (5 GHz 802.11s, HE40, DFS   │
│               │                                                         pair hashed; off on uas)  │
│               └─ usb0 (EUD gadget; static mdb entries: SA, GeoChat, primary + secondary TG)       │
│          br0 addresses: 10.73.N.1/16 + anycast service IP 10.73.255.254 (never crosses bat0)      │
│          eth0: dev port, or WAN on gateways (never bridged; NAT masquerade br0 → eth0)            │
├───────────────────────────────────────────────────────────────────────────────────────────────────┤
│ NixOS 26.11: erofs root + dm-verity (A/B) · /persist · systemd (RuntimeWatchdogSec) ·             │
│        Linux latest stable, pinned per release (ADR-062) · driver of the chosen Wi-Fi card        │
│        (AW7916: mt76 mt7915e) + pinned linux-firmware                                             │
│ Boot: TI ROM → tiboot3 (R5 SPL + TIFS) → tispl (TF-A, OP-TEE, DM fw, A53 SPL) → U-Boot (EFI)      │
│       → systemd-boot → UKI            (x86-bench: platform UEFI → systemd-boot → UKI)             │
└───────────────────────────────────────────────────────────────────────────────────────────────────┘
```

Reuse map (ADR-048): links/mesh via wpa_supplicant and the rust-netlink crates (`wl-nl80211`; ADR-093, ADR-168) plus
batctl JSON / batman genl; network via systemd-networkd, nftables (JSON API or generated files), tc, dnsmasq; voice and
video via GStreamer (`gstreamer-rs`), LQ scaling via libyuv, RTSP to the EUD via MediaMTX; SA via TAK protobuf
definitions (`takproto`) + `prost`, `quick-xml`, gpsd, chrony; EUD via the `usb-gadget` crate (configfs); updates via
systemd-sysupdate + systemd-boot boot counting. Details in `07-software.md`.

Driver independence (ADR-063): `skein-radiod` and `skein-linkd` use nl80211/cfg80211 only; driver-specific
behaviour (firmware-hang detection, driver reload, coverage-class quirks, debugfs) lives in per-driver quirk modules
(`mt7915e`, `mt7996e`, `ath12k`). Kernel (ADR-062): latest stable mainline, pinned per Skein release and bumped at
each mainline release; CI builds the next kernel early. Out-of-tree batman-adv (+ fast-repair patch), the
wpa_supplicant patches and the Wave5 firmware must keep up (risk N17).

## 4. Interfaces and addresses

| Interface | Role | MAC (NN = node ID in hex) | Address / notes |
|---|---|---|---|
| `mesh24` | 2.4 GHz 802.11s mesh point; batman **primary** hard interface | `02:73:00:NN:00:24` | also the batman originator address; channels 1+5 HE40 |
| `mesh5` | 5 GHz 802.11s mesh point; batman hard interface | `02:73:00:NN:00:05` | one DFS HE40 pair per mesh, hashed from the mesh ID; only with `mounting = ground` (off on `uas`, down while unset) |
| `bat0` | batman-adv soft interface | `02:73:00:NN:00:01` | port of `br0` |
| `br0` | bridge `bat0` + `usb0` | `02:73:00:NN:00:01` | `10.73.N.1/16`; DHCP scope `10.73.N.100–199`; anycast service IP `10.73.255.254` (same on every node; ARP and IP for it are dropped on `bat0`, so it never crosses the mesh; ADR-065) |
| `usb0` | USB-C Ethernet gadget (EUD): NCM in configuration 1 + ECM fallback, self-powered | device side `02:73:00:NN:00:0E` (unchanged) | host-side (EUD) MAC = factory EUI-48 from the Microchip 24AA02E48 EEPROM (I²C; breakout on v1 eval kits, on-board on v2), globally administered so Android names the link `eth*` (ADR-065); permanent mdb entries for SA, GeoChat, primary + secondary TG |
| `eth0` | Ethernet: dev access, or WAN on gateways | hardware MAC | WAN (`gateway.uplink_enabled`): DHCP client; never bridged |

- Names are fixed by udev/systemd-networkd rules generated from Nix.
- The gateway originator MAC maps directly to a node ID and address: `02:73:00:GG:00:24` → G → `10.73.G.1`
  (no gossip dependency). If `mesh24` is down and `mesh5` became primary, `02:73:00:GG:00:05` decodes the same way.
- Hostname `skein-N`, DNS name `skein-N.mesh` (dnsmasq hosts file built from gossip).

## 5. Service dependency graph

```
skein-radiod ──► wpa_supplicant@mesh24, @mesh5 ──► batman-adv bat0 (mesh24 added first) ──► br0 (+ usb0) ──► dnsmasq
     │            (@mesh5 only with mounting = ground: hashed DFS pair, CAC 60 s, radar → next pair of the order)
     ├──► after mesh join: mesh_nolearn 1 over nl80211 (with mesh_fwding=0); one coverage class per node (max of bands)
     ├──► bridge mdb on usb0 (SA, GeoChat, primary + secondary TG); anycast service IP on br0; nftables (bridge
     │    filters incl. anycast drop on bat0, DSCP rewrite, container CS1; NAT on gateways), tc caps
     ├──► gateway: uplink health (carrier + DHCP lease + ping 2 targets / 5 s) ──► batman gw_mode server|client
     ├──► reads selected gateway ──► default route, dnsmasq upstream, chrony servers
     └──► radio recovery: reload the card driver (quirk module; mt7915e on AW7916) on linkd's firmware-hang report
          (≤ 3 per 10 min, then reboot)

skein-linkd ◄── nl80211 + batman genl + wpa_supplicant ctrl + driver quirk module (mt7915e: kernel log
                "Message %08x (seq %d) timeout")
     ├──► wpa_supplicant: MESH_PEER_REMOVE (dead / gray-zone peer) ──► station gone ──► batman marks the
     │    neighbour dead at its next ELP run ──► fast-repair Part A (link throughput 0 in route comparison)
     ├──► per-band health / firmware hang ──► skein-radiod
     └──► path/link API + congestion hints ──► skein-videod, skein-cotd, skein-gossipd, skein-dashboard

skein-gossipd ◄─► gossipd on other nodes (239.73.0.1:7373)
     └──► node table ──► skein-dashboard · skein-radiod (hosts file) · skein-cotd (EUD-attached flags, video
                         sources) · skein-pttd (talker names) · skein-videod (sources)

skein-eudd ──► usb0 in br0 (host MAC from 24AA02E48); EUD-attached state ──► skein-cotd (marker suppression),
               skein-gossipd
gpsd ──► chrony, skein-cotd (owns the merged position: own GNSS, else EUD self-position) ──► skein-gossipd
skein-videod (viewer) ◄── linkd path throughput to S ──► MediaMTX joins the HQ or LQ group of S ──► RTSP :8554 to the EUD
skein-cotd ◄──► CoT TCP clients on 10.73.255.254:8087 (iTAK) ◄──► SA / GeoChat multicast (no echo to the sender)
skein-pttd ◄──► umurmur (bridge client per talkgroup channel; EUD clients at 10.73.255.254:64738)
```

Start order (systemd): radiod → (wpa_supplicant@mesh24/@mesh5, bat0, br0, nftables, tc, dnsmasq) → linkd, gossipd,
eudd, gpsd, chrony → umurmur, MediaMTX, pttd, videod, cotd → dashboard. Every service tolerates the others being
down (retry with backoff). `mesh24` never waits for `mesh5`: every node is reachable over 2.4 GHz during the 60 s DFS
CAC.

Reliability (ADR-053; risks N1, N8): recovery without operator action (T27).

| Layer | Mechanism | Limit (T27) |
|---|---|---|
| Kernel / system | systemd `RuntimeWatchdogSec=30s` drives the hardware watchdog; `RebootWatchdogSec=10min` | kernel hang → hardware reset ≤ 60 s |
| Services | `Type=notify`, `Restart=always`, per-service `WatchdogSec=10s`; `StartLimitBurst=5` in 60 s → reboot | service recovery ≤ 15 s |
| Radio | `skein-linkd` detects a firmware hang (no TX/RX progress on a band for 10 s while peers are expected, or a driver-specific sign from the quirk module, e.g. mt76's `Message %08x (seq %d) timeout` in the kernel log, ADR-211); `skein-radiod` reloads the card driver via the quirk module (`mt7915e` on the AW7916; both bands restart; `mesh5` then needs its CAC), at most 3 reloads per 10 min, then reboot | radio recovery ≤ 60 s; `mesh5` ≤ 60 s plus its CAC (ADR-194) |

## 6. Data flows

EUD access (ADR-065): the attached phone reaches node-local services on the anycast service IP `10.73.255.254`
(RTSP `:8554`, CoT TCP `:8087`, NTP `:123`, dashboard `:80`, Mumble `:64738`); multicast (SA, GeoChat, PTT) uses the
mesh groups. Android: mobile data OFF while using Skein (Android keeps the USB Ethernet link as a non-default
network; node-local unicast — RTSP video, dashboard, Mumla — needs it; V-EUD-5). iPhone: iOS 18 or later.

### 6.1 Voice (PTT, ADR-044)
1. Headset (TP-120 via an in-line PTT on the NATO 6-pin adapter, ADR-066): PTT on pin C → CM108 HID GPIO →
   `skein-pttd` checks the floor of the primary TG (busy if a non-local SSRC was heard within 300 ms → busy tone,
   no TX). Capture is always open; PTT only flips a TX gate; PTT key-up to TX ≤ 100 ms.
2. GStreamer TX: `alsasrc` → `opusenc` (48 kHz mono, 20 ms, 24 kb/s, in-band FEC with loss hint 10–30 % adapted from
   jitter-buffer gap statistics, DTX off) → `rtpopuspay` (PT 111; marker bit only on the first packet of a
   talkspurt; continuous timestamps; per-node SSRC) → `udpsink` to the primary TG `239.73.16.n : 40000+2n`, DSCP CS6.
   RTCP SR + SDES (CNAME, NAME = callsign) every 5 s and once at talkspurt start.
3. Mesh: every node's pttd joins its primary + secondary TG; batman sends each packet (≈ 150 B) in its multicast
   packet type, one ACKed frame per next hop (`04-networking.md` §8, ADR-171). CS6 → UP6 → AC_VO at every hop.
   Permanent bridge mdb entries on `usb0` for the primary + secondary TG deliver them to the EUD without IGMP; other
   TGs reach the EUD only after its own IGMP join.
4. GStreamer RX: `udpsrc` → `rtpjitterbuffer` (adaptive 40–120 ms; starts on any packet → late join; resets on SSRC
   change) → `rtpopusdepay` → `opusdec` (in-band FEC decoded, PLC up to 200 ms) → `audiomixer` (primary 0 dB,
   secondary −6 dB, secondary ducked a further −12 dB while primary active) → `alsasink`. Collision: lock to the
   first talker for the talkspurt; ignore other SSRCs until 300 ms silence.
5. Talker ID: RTCP SDES NAME + gossip `TalkerEvent` → dashboard.
6. ATAK Vx on an Android EUD sends/joins the TG groups directly; `usb0` ingress rewrites its DSCP to CS6.
   Mumble client on an EUD (iPhone: App Store app "Mumble (new)", backup "Wumble – Mumble"; Android: Mumla,
   best-effort) → local `umurmur` at `10.73.255.254:64738`, channel `TGnn` → pttd bridge client (Rust Mumble crate)
   ↔ multicast.
7. Budget: ≈ 150–200 ms mouth-to-ear over 3 hops (capture 20, encode 5, network 30, jitter 60, playback 40);
   requirement ≤ 300 ms unloaded, ≤ 400 ms under video load.

### 6.2 Video (ADR-064; amends ADR-045, ADR-057)
1. Source node S: SDI → bridge → CSI-2 → V4L2 capture (UYVY; buffers ≥ 3840 × 1088 bytes because Wave5 rounds
   1080 to 1088, 1080 cropped via `S_SELECTION`) → GStreamer `tee` → two renditions from a **fixed bitrate ladder**,
   H.264 only, GOP 1 s:
   - HQ: Wave5 (`v4l2h264enc`) takes UYVY directly (zero-copy); per-source setting, default 1080p30 @ 3 Mb/s
     (option 720p60 @ 3 Mb/s) → `239.73.32.S:5600`.
   - LQ: CPU scaling with libyuv (NEON: UYVY → I420 + downscale) → Wave5 → 640×360 @ 15 fps @ 0.5 Mb/s
     → `239.73.33.S:5600`. A hardware scaler is used only once a mainline-compatible path exists (risk R4).
   - Both: `mpegtsmux` → `udpsink` (4 × 188 B = 752 B payload per datagram, DSCP CS3, tc police 5 Mb/s per node).
     Max 2 simultaneous sources per mesh.
2. Viewer node V: every node runs MediaMTX as RTSP server on the anycast service IP. When its EUD opens
   `rtsp://10.73.255.254:8554/skein-<S>`, V joins the HQ group of S if the batman path throughput to S (linkd path
   API) is ≥ 1.5 × the HQ bitrate for 10 s, else the LQ group; it switches at keyframes with hysteresis (ADR-070 D1:
   down to LQ when the path is < 1.2 × HQ for 3 s or MPEG-TS loss > 2 % over 5 s; ≥ 10 s between switches). MediaMTX relays the joined rendition to the EUD over USB (no mesh cost).
3. Mesh delivery: video groups are joined by viewer nodes' MediaMTX, not by EUD IGMP (no static mdb entry for
   video); batman sends each datagram in its multicast packet type (4 × 188 B datagrams fit up to 79 subscriber
   nodes, `04-networking.md` §8, ADR-171), so video is never flooded.
4. Markers: `skein-cotd` publishes one camera marker per source = one "auto" video entry for ATAK and iTAK (type
   `b-m-p-s-p-loc`, `__video` URL `rtsp://10.73.255.254:8554/skein-<S>`, valid on every node because the anycast IP
   is node-local; open: uid of the single camera marker), every 30 s and on change, stale 5 min, when the source
   has a position; gossip `VideoSource` carries groups, bitrate, resolution, CoT UID. iTAK plays only
   RTSP/RTSPS/RTMPS (no UDP multicast), so ATAK and iTAK both use RTSP (V-VID-6).
5. No rate adaptation in v1: mainline Wave5 reads the bitrate only at `STREAMON` and has no `FORCE_KEY_FRAME`
   control. The source-side receiver reports (UDP 5610), queue-delay probes (UDP 5611) and the rate feedback loop
   are dropped in v1; they may return with the adaptive encoder once TI's out-of-tree Wave5 patches (runtime
   bitrate, force key frame) are ported (later task, `04-networking.md` §18).

```
 source S:  capture ─┬─ Wave5 HQ ──────────► 239.73.32.S:5600 ═╗
                     └─ libyuv ─ Wave5 LQ ─► 239.73.33.S:5600 ═╣ mesh (viewer nodes only)
 viewer V:  MediaMTX joins HQ or LQ (path throughput to S) ◄═══╝ ──RTSP :8554──► EUD (ATAK / iTAK, "auto" entry)
```

### 6.3 Situational awareness (ADR-047, ADR-065)
- Android ATAK: SA (`239.2.3.1:6969`) and GeoChat (`224.10.10.1:17012`) multicast crosses the flat L2; `usb0`
  ingress rewrites it to AF41. Every node's `skein-cotd` joins both groups and permanent bridge mdb entries on `usb0`
  forward them to the EUD, so they reach every EUD even if the phone never sends IGMP (T22, V-NET-11). The CoT TCP
  endpoint is also available to ATAK.
- iTAK: always the CoT TCP endpoint `10.73.255.254:8087` (plain TCP, configured as a TAK server). `skein-cotd`
  bridges mesh SA and GeoChat ↔ TCP clients; a client's own CoT is republished to the mesh multicast groups and not
  echoed back to the sender. No dependence on iOS multicast over USB (V-EUD-6).
- Radio marker: type `a-f-G-U-U-S-R`, uid `SKEIN-<N>`, callsign = node callsign (none set → `skein-N`), every 10 s
  or 25 m movement (×3 slower under the linkd congestion hint), stale 5 min, TAK protobuf mesh format by default
  (per-node switch to XML), egress pinned to `br0`.
- Suppressed while an EUD is attached (USB link up + active DHCP lease + ARP reply): one icon per person.
  Unattended relays and other nodes without an attached EUD (e.g. one left in a vehicle cabin) keep their marker;
  camera markers are always shown.
- Position sharing: `skein-cotd` owns the merged position and publishes it to `skein-gossipd` (`NodeAnnounce`).
  Own GNSS first; without a fix, the radio adopts the attached EUD's self-position (CoT from the EUD's IP only, only
  the EUD's own PLI uid learned from its first self-report). With a fix, the radio sends NMEA (GGA + RMC ≥ 1 Hz with
  current UTC) to an Android EUD on UDP 4349 (ATAK Network GPS; per-node toggle, default on). iTAK has no
  external/network GPS input: iPhones use their own GPS; the radio's position reaches them via radio PLI.
- GNSS: u-blox NEO-F10T (L1/L5) + PPS (3.3 V, `pps-gpio`) → gpsd + chrony; without GNSS, mesh time sync via chrony
  peering.

### 6.4 Gateway and default route (ADR-043)
```
 EUD ─usb0─ node 7 (gw_mode client) ════ mesh ════ node 1 (gw_mode server) ─eth0 (WAN, DHCP client)─ Internet
            default route via 10.73.1.1 on br0              NAT masquerade br0 → eth0, WAN input drop, MSS clamp
            dnsmasq upstream = 10.73.1.1                     no forwarding WAN → mesh
```
1. Gateway (`gateway.uplink_enabled`, Ethernet = WAN): `skein-radiod` configures WAN DHCP client, NAT, WAN
   input drop (established/related only), MSS clamp and batman `gw_mode server` with the advertised uplink bandwidth
   (default 10/10 Mbit/s, configurable). Uplink health: carrier + DHCP lease + ping to 2 configurable targets every
   5 s; 3 failures → withdraw the gateway (`gw_mode client`), 3 successes → restore.
2. Other nodes: `gw_mode client`; radiod reads batman's selected gateway (originator MAC) → G → default route via
   `10.73.G.1` on `br0`; local dnsmasq forwards to the gateway's dnsmasq; chrony may add internet NTP servers.
3. EUD default-route toggle (per node, default off): off = DHCP without options 3 (router) and 6 (DNS) (phone
   keeps cellular); on = DHCP option 3 = `10.73.N.1` only (ADR-065), the node forwards to the selected gateway, EUD
   internet traffic marked CS1 and capped. Failover ≤ 30 s (REQ-NET-13, T23). Details: `04-networking.md` §11.

### 6.5 Gossip (ADR-046)
`skein-gossipd` multicasts protobuf packets (≤ 900 B, raw prefix `SKG1` + protobuf envelope, truncated HMAC-SHA256
over the whole packet, ADR-060) to `239.73.0.1:7373` on `br0`, TTL 1,
DSCP AF41 → batman multicast packet type to all nodes → node table → dashboard (node table, map, topology,
warnings), radiod (hosts file), cotd, pttd, videod. Not used for gateway selection. Spec: `04-networking.md` §14.

### 6.6 Configuration
Dashboard form → `skein-dashboard` previews it (shared schema in `skein-common`) → sends the draft to `skein-radiod`'s
`POST /apply` (the passphrase by `PUT /passphrase`; ADR-182) → radiod checks it, writes `/persist/skein/node.toml`
and computes the target state (etsi profile + mounting + mesh ID → hashed `mesh5`
pair; per-band antenna gain (default 5 dBi) / feed loss (default 0, ≤ 3 dB) / requested power → TX power per
`05-regulatory-profiles.md`) → applies (wpa_supplicant configs, batman via genl, bridge mdb, nftables, tc, dnsmasq,
routes) → reports the result. Changing `mounting` affects `mesh5` only (`ground` → 60 s CAC before it transmits;
`uas` or unset → `mesh5` down); `mesh24` stays up. Invalid channel/power is rejected (T28); a failed validation
takes down only the affected band. No per-node channel or width override in v1.

### 6.7 Telemetry
Each daemon: `/run/skein/<svc>.sock` → `GET /status` (JSON), `GET /metrics` (Prometheus); prometheus-node-exporter
(wifi collector) adds system and nl80211 metrics. The dashboard aggregates locally at `http://10.73.N.1/metrics`;
gossip (`NodeAnnounce`, `LinkSummary`) shares summaries mesh-wide; a laptop scrapes all nodes. Logs are volatile
(ADR-019).

### 6.8 Updates
Laptop on USB-C → `http://10.73.N.1/update` (upload update archive) or `skeinctl update` over SSH → `systemd-sysupdate`
installs root partition + UKI into the inactive slot → reboot → systemd-boot boot counting; after 3 failed boots it
falls back (see `07-software.md` §5; RAUC is the documented fallback design).

## 7. Storage layout (eMMC)

| Partition | FS | Size (initial) | Content |
|---|---|---|---|
| bootloader | raw | per SoC | tiboot3, tispl, U-Boot (+ env redundant) |
| ESP | vfat | 256 MiB | systemd-boot, UKIs for slot A and B (boot counting in file names) |
| root-a / root-b | erofs + dm-verity | 2 GiB each | NixOS system closure |
| persist | ext4 | ≥ 2 GiB | `/persist/skein/node.toml`, SSH host keys, mesh passphrase, node identity |
| containers | ext4 | rest | podman storage (research workloads) |

Power-pull robustness (T26: config intact after ≥ 50 cycles) concerns `persist`.

Factory reset (ADR-053): triggers are the dashboard, `skeinctl` (local USB-C access is trusted) and a "factory reset"
boot-menu entry (systemd-boot) on evk and x86-bench; v2 adds the volume knob pressed at power-on. It wipes `persist`
and `containers` and keeps both root slots.

## 8. Identity

- **Node ID** `N` ∈ 1–254, set at provisioning (`node.toml`, or the image's `skein.settings.node.id`); no band runs without one
  (ADR-079). The dashboard suggests `node-id-v1`, a hash of the SoC unique ID (x86-bench and sim: `/etc/machine-id`);
  duplicate detection via gossip (conflict flag, never reboot) + ARP probe on `10.73.N.1`.
- **Addresses:** `10.73.N.1` (management, `br0`), EUD scope `10.73.N.100–199`; **MACs** deterministic (§4).
- **Hostname** `skein-N` / `skein-N.mesh`, set by `skein-radiod` once N is known (`skein` before; ADR-086); **callsign** optional free text (radio CoT, RTCP NAME, gossip; required
  only in the later ham profile, L5); without a callsign, CoT uses `skein-N` as callsign/display name.
- **Mounting** `ground` | `uas`, no default: while unset, `mesh24` runs, `mesh5` stays down and the dashboard shows
  a banner; `uas` keeps `mesh5` off (`04-networking.md` §15).
