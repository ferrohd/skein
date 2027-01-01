# 09 — Roadmap and Work Breakdown

No dates (ADR-002). Order is by dependency. Each task has a definition of done (DoD).
Task IDs `WPx.y` are stable; reference them in issues, branches and commits (`wp1.3: …`).
WPR (x86 RF bench) tasks are numbered `WPR.1`, `WPR.2`, … (`R.n` in the table below).

## 1. Milestone flow

```
WP0 Bootstrap (M0)
 └─► WP1 Simulator
      └─► WP2 Core services incl. WP2.10 fast-repair patch + sim validation (M1)
           └─► WPR x86 RF bench (MR) ◄── WPR.1 box + card decision, vendor docs, purchase (start early)
                └─► G1 SoM gate = WP3.2 ◄── WP3.1 SoM desk research (start early)
                     └─► WP3 Platform ─┬─► WP4 Radios on SoM (port WPR results) ─┐
                                       ├─► WP5 Video ────────────────────────────┤
                                       ├─► WP6 Voice ────────────────────────────┼─► WP9 Integration (M3) ─► AT-v1 = M4
                                       └─► WP7 EUD + GNSS + position sharing ────┤
WP8 Bench rig (procure early, assemble before WP9) ──────────────────────────────┘

M4 = v1 ─► WP10 Carrier + enclosures + battery + PD (M5) ─► field trials (M6)
Later (after v1): WP5.6 adaptive video encoder · L1 RoIP · L2 ATAK plugin · L3 Bluetooth · L4 BLOS mesh-over-IP ·
L5 US profiles
```

| Milestone | Reached when |
|---|---|
| M0 | WP0 done |
| M1 | WP1 + WP2 done, incl. WP2.10 (fast repair validated in sim) |
| MR | WPR done (WPR.1–WPR.8; WPR.9 removed in Rev 2.2; results in `bench/results/`) |
| G1 | WP3.2 done (SoM ADR recorded; PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot, card power via riser acceptable) |
| M2 | WP3–WP7 done on at least 2 kits (WP5.6 is after v1) |
| M3 | WP8 + WP9.1–9.5 done with 6 kits |
| M4 (v1) | AT-v1 passes (WP9.6) |
| M5 | WP10.1–10.6 |
| M6 | WP10.7 field trials pass |

### Task ID changes in Revision 2

| Rev 1 | Rev 2 |
|---|---|
| WP1.4 HaLow band emulation | WP1.4 per-frame airtime accounting (HaLow removed) |
| — | WP1.8 T22–T25 scenarios (new) |
| G2 "stock batman sufficient?" | replaced by WP2.10 fast-repair patch + sim validation |
| — | WPR.1–WPR.9 x86 RF bench (new work package) |
| WP4.1 mt76 5 GHz · WP4.2 HaLow · WP4.3 dual-band · WP4.4 measurements | WP4.1 MT7916 both bands · WP4.2 regdb + `etsi` DFS channel plan + mounting (incl. MIMIT enquiry) · WP4.3 measurements |
| — | WP5.5 video feedback loop (new) |
| WP7.3 EUD setup guide | WP7.4 (WP7.3 = position sharing, new) |
| WP9.4 AT-v1 · WP9.5 v1 docs | WP9.6 · WP9.7 (WP9.4 gateway failover, WP9.5 reliability, new) |

### Task changes in Revision 2.2

| Rev 2.1 | Rev 2.2 |
|---|---|
| WPR.9 HE ER-SU trial | removed (ER-SU → later research, ADR-063); ID not reused |
| WP4.2 incl. MIMIT enquiry | WP4.2 without enquiry; assumptions A-REG-1..4 (ADR-068, `10-risks-open-items.md` §3) |
| WP5.5 video feedback loop | WP5.5 per-viewer HQ/LQ selection via node-local RTSP (ADR-064); the feedback loop moves to WP5.6 |
| — | WP2.11 node-local RTSP relay with HQ/LQ auto selection in sim (new) |
| — | WP5.6 port TI wave5 runtime bitrate/force-IDR patches → adaptive encoder (new, after v1) |

## 2. Work packages

### WP0 — Repository bootstrap (no hardware)

| ID | Task | Depends | DoD |
|---|---|---|---|
| 0.1 | Create public GitHub repo `skein`; LICENSE (AGPL-3.0), `LICENSES/` (REUSE), README, CONTRIBUTING (DCO, Conventional Commits); copy this folder to `docs/plan/` | — | `reuse lint` passes |
| 0.2 | Flake: devShell, treefmt, git-hooks, crane; pin nixpkgs NixOS 26.11 (`nixos-26.11`); kernel policy (ADR-062): latest stable mainline (`linuxPackages_latest`), pinned per Skein release, bumped at each mainline release, CI job building the next kernel early; choose the pinned batman-adv release (latest release at bootstrap; built out-of-tree; base of the fast-repair patch, WP2.10); Rust workspace with `skein-common` + `skeinctl --version`; CI (fmt, clippy, nextest, `nix flake check`) | 0.1 | CI green on PR; nixpkgs, kernel and batman-adv versions recorded in the flake; next-kernel CI job runs |
| 0.3 | Cachix; aarch64 CI job (`ubuntu-24.04-arm`) building crates for aarch64; Mac remote builder how-to in `docs/` | 0.2 | aarch64 artefacts cached |
| 0.4 | NixOS module skeleton `skein.*` options; `profiles.nix` with the `etsi` profile (`fcc`/`ham-us` kept as L5 appendix data only), `mounting` = `ground` \| `uas` (default unset → `mesh5` down at runtime), and the build-time assertions of `05-regulatory-profiles.md` (`mesh5` pairs only from the DFS set 100+104 / 108+112 / 132+136 in 5470–5725 MHz with DFS on and ≤ 27 dBm EIRP, weather-radar pairs excluded; `uas` → `mesh5` off; `mesh24` ≤ 20 dBm EIRP and HE40 pair inside the band; antenna gain ≥ 0; feed loss ≥ 0, values above 3 dB clamped (ADR-060, ADR-072)); T8 test | 0.2 | invalid profile/mounting/channel/power combinations fail evaluation; T8 in CI |

### WP1 — Simulator (no hardware)

| ID | Task | Depends | DoD |
|---|---|---|---|
| 1.1 | `simhost` NixOS VM: kernel with `mac80211_hwsim`, wmediumd (Mininet-WiFi fork `ramonfontes/wmediumd`, branch `mininet-wifi`, packaged in Nix; ADR-063), nspawn container template; spawn N containers with 2 hwsim phys each (native 2.4 GHz + 5 GHz) | 0.4 | 5 containers, each `iw dev` shows its 2 radios |
| 1.2 | Static mesh in sim (temporary scripts or radiod v0): wpa_supplicant mesh + SAE on `mesh24` + `mesh5`, batman (same module as hardware), bridge | 1.1 | 5 nodes ping multi-hop over both bands; `mesh-3` VM test in CI |
| 1.3 | `skein-sim`: scenario parser, mobility/propagation models ported from Mininet-WiFi → path loss → SNR, wmediumd runtime updates via the fork's wserver socket (SNR_UPDATE / ERRPROB_UPDATE / POSITION_UPDATE); per-node `mounting` (`ground` \| `uas`) in scenarios; `mesh5` on the hashed channel pair of the mesh | 1.2 | `chain-k` with link cut shows reroute in logs; a `uas` node (`mesh5` off) stays reachable over `mesh24` |
| 1.4 | Per-frame airtime accounting per band: beacons, ELP (incl. unicast probes), OGM, peering, 3× wireless rebroadcast of flooded frames, gossip | 1.3 | T11 metric produced for N = 10 |
| 1.5 | Scale to 50 nodes; startup/memory tuning | 1.4 | `cold-start` at 50 nodes (`--nodes 50`, ADR-187) runs 3× reproducibly; T1 report |
| 1.6 | Metrics scraping → CSV → Markdown report with plots | 1.3 | report generated per run |
| 1.7 | EUD namespaces + traffic generators (RTP PTT, CoT, video subscriber, bulk); EUD variant that never sends IGMP | 1.3 | scenario `[[traffic]]` kinds all work |
| 1.8 | Scenarios for T22–T25: `eud-no-igmp` (T22), `gateway-failover` (T23), `dfs-radar` with hwsim radar injection via debugfs `dfs_simulate_radar` (needs hwsim `channels=1`, no channel contexts; reference: hostap `test_mesh_peer_connected_dfs`) (T24), end-to-end MTU/MSS with TCP + TLS at 1500 across hops (T25); plus `dense-50`, `degraded-not-dead` | 1.5, 1.7 | scenarios run nightly with assertions; pass/fail tracked by the WP2 tasks below |

### WP2 — Core services (sim first)

| ID | Task | Depends | DoD |
|---|---|---|---|
| 2.1 | `skein-common`: profile parser (profile data checked by Nix only, ADR-076), node config schema + validation (mounting rules, antenna data; same rules as the Nix assertions on the defaults), TX power/EIRP formula, node ID + addressing + deterministic MACs; `skein-runtime`: IPC, metrics and watchdog helpers (ADR-075); gossip protobuf (`skein-proto`) | 0.2 | unit tests; T8 test |
| 2.2 | `skein-radiod`: driver-agnostic (nl80211/cfg80211 only) with per-driver quirk modules (mt7915e, mt7996e, ath12k: firmware-hang detection, driver reload, coverage-class quirks, debugfs; ADR-063); profile + mounting apply/reconcile; `etsi` DFS channel plan on every `ground` node (`mesh5` pair from the hash of the mesh ID, CAC 60 s at boot, on radar the next pair of the same hashed sequence, `mesh5` down + dashboard alarm when no pair is available, back to the first pair after non-occupancy); `uas` → `mesh5` off, mounting unset → `mesh5` down (both keep `mesh24`); failed regulatory validation takes down only the affected band; wpa_supplicant 2.12 configs (802.11s link settings, ADR-040) with OpenWrt hostapd patches 010/011/012 (mesh DFS), 464 (mesh OBSS check) and 301 (mesh noscan → forced HE40 on 2.4 GHz); `mesh_nolearn 1` via `iw` after join (with `mesh_fwding=0`); coverage class one value per node (max of the two band settings); batman genl options; deterministic MACs (`02:73:00:NN:…`); bridge (multicast snooping, IGMP querier, static mdb entries on `usb0` for SA, GeoChat and the primary + secondary TGs); IPv4 only on the mesh and EUD interfaces, only IPv4 and ARP across `bat0` (ADR-180); anycast service IP 10.73.255.254 on `br0` with ARP and IP for it dropped on `bat0` by the nftables bridge filter (ADR-065); nftables (bridge filter, DSCP rewrite on EUD ingress, bulk marking); tc caps; dnsmasq (hosts file from gossip; EUD DHCP without options 3/6 unless the EUD default-route toggle is on, then option 3 only); MTU 1560 / MSS clamp; stock regdb (country IT); TX power per band (configured value = total across chains); gateway (WAN DHCP, NAT, WAN input drop, uplink health check, `gw_mode` server/client, default route via the batman-selected gateway, EUD default-route toggle) | 2.1, 1.2 (1.8 for T23–T25) | T4, T23, T24, T25, T28 pass in sim; `qos-marks` and `dhcp-isolation` VM tests; the anycast service IP answers only on the local node |
| 2.3 | `skein-gossipd`: own protocol (ADR-046: raw prefix `SKG1` + protobuf envelope, NodeAnnounce, LinkSummary, TalkerEvent, VideoSource, SyncRequest), truncated HMAC-SHA256 over the whole packet (ADR-060) with an HKDF-SHA256 key (mesh passphrase, salt = mesh ID), stale/expire, node-ID conflict flag | 2.1 | T16 passes at 50 nodes; T30 passes |
| 2.4 | `skein-linkd` v0 (telemetry per band: throughput, signal, tx-fail, channel busy, control airtime; path API; metrics) → v1 (gray-zone handling, per-band health, radio firmware-hang detection reported to radiod, peer removal made visible to fast repair at the next ELP run, dry-run); nl80211/cfg80211 only, driver specifics in the quirk modules | 2.2 | T15 passes in sim; peer removal leads to a fast-repair reroute (with 2.10); V-NET-8 answered |
| 2.5 | `skein-pttd` sim build on GStreamer: 16 TGs, dual-watch mix, floor control, late join, talker ID (RTCP SDES), Opus FEC decode + adaptive loss hint, adaptive jitter buffer, DSCP CS6; Mumble bridge with umurmur on the anycast service IP :64738 (iPhone client "Mumble (new)", ADR-065) | 2.1, 1.7 (1.8 for T22) | T5 (sim), T19 pass; T22 voice part passes |
| 2.6 | `skein-cotd`: radio marker (`a-f-G-U-U-S-R`, TAK protobuf, XML fallback), suppression while an EUD is attached, camera markers (one "auto" entry per video source: `b-m-p-s-p-loc`, `__video` = `rtsp://10.73.255.254:8554/skein-<S>`, ADR-064), CoT TCP streaming endpoint on 10.73.255.254:8087 (plain TCP; bridges SA 239.2.3.1:6969 and GeoChat 224.10.10.1:17012 ↔ TCP clients; the client's own CoT is republished to the mesh groups; no echo back to the sender; ADR-065), position sharing (EUD self-position adoption, NMEA GGA+RMC ≥ 1 Hz to the Android EUD on UDP 4349) | 2.3, 1.7 (1.8 for T22) | CoT parsed correctly by a test client in an EUD namespace; a TCP test client receives SA/GeoChat and its own CoT reaches the mesh without echo; suppression and position-sharing cases tested; T22 SA/GeoChat part passes |
| 2.7 | `skein-dashboard` v0: status, node list, map, topology, links per band, talkgroups, gateway status, `mesh5` DFS state (CAC, radar move, no-pair alarm), warnings (node-ID conflict, profile mismatch, mounting unset); config editing incl. mounting (with confirmation), antenna gain / feed loss per band, EUD default-route toggle, NMEA-to-EUD toggle, accessory-power toggle (ADR-066); `/metrics`; LAB MODE banner | 2.2, 2.3 | manual review + HTTP integration tests |
| 2.8 | `skeinctl` (status, links, paths, tg, profile, update, dump) | 2.2 | documented commands work in sim |
| 2.9 | Timer/overhead study: T11/T12/T7 matrix over widths, `orig_interval`, `elp_interval` with the full overhead model (2.4/5 GHz budgets) | 1.5, 2.4, 2.10 | report; ADR-038 timers (1000/1000 ms) confirmed or superseded by a new ADR; REQ-NET-06 checked (≤ 10 % control airtime per band at ≤ 8 nodes in range, ≤ 20 % at 20 in range / 50 total; levers if exceeded: adaptive ELP 2–3 s, `beacon_int` 1000 TU, `max_peer_links` 8) |
| 2.10 | Fast-repair batman patch, Part A only (ADR-038; Part B dropped for loop risk): router throughput = min(stored OGM path throughput, current link throughput), the current link throughput forced to 0 as soon as the neighbour is dead (station gone / ELP `-ENOENT`, or no ELP for 3 × `elp_interval`) via a flag set by the ELP worker; module parameter `fast_repair`; in `nix/pkgs/batman-adv/patches` on the release pinned in WP0.2, used by sim, x86 bench and SoM; sim validation: T3/T12 with/without fast repair (dead link, degraded link, node crash), loop checks under churn. Fast repair is not one of the patented mechanisms (V-PAT-1 closed) | 0.2, 1.5 (1.8 for `degraded-not-dead`) | dead-link reroute p95 ≤ 1.5 s on dual-band paths with `fast_repair=1` (REQ-NET-07); degraded links switch at the next OGM from a better neighbour; no routing loops in churn scenarios; with/without report; if p95 > 1.5 s: lower `elp_interval` on `mesh5`, then `orig_interval` 500 ms (re-check T11). Replaces gate G2 |
| 2.11 | `skein-videod` viewer side in sim (ADR-064): node-local MediaMTX RTSP server on the anycast service IP (`rtsp://10.73.255.254:8554/skein-<S>`); when the local EUD opens it, the node joins the HQ multicast group of source S if the batman path throughput to S is ≥ 1.5 × HQ bitrate for 10 s, else LQ; switches at keyframes with hysteresis; test sources in sim | 2.2, 2.3, 2.4, 1.7 | an RTSP client in an EUD namespace plays the stream; a path fade switches it HQ → LQ and back at keyframes; selection decision tests in CI |

### WPR — x86 RF bench (before G1)

Same NixOS modules on 3–4 x86 mini PCs with Wi-Fi cards (`skein.platform = "x86-bench"`, ADR-050). AW7916 is the
provisional reference card for software development; the final card is chosen at WPR.1 (ADR-061).
Phones attach through USB-C Ethernet adapters (RTL8153 with PD pass-through). Results go to `bench/results/`.
The bench stays as a regression rig after MR.

| ID | Task | Depends | DoD |
|---|---|---|---|
| R.1 | Box decision: bench option A/B/C (`06-hardware.md`: A Protectli VP2430e + AW7916-AED; B CWWK N150 + ACM2BM-2E1 + AED, buy one first; C used APU2 + AW7916-NPD). Card decision (ADR-061): request the signed EU DoC + EN 301 893 (master DFS) + EN 300 328 v2.2.2 reports from AsiaRF (AW7916, AW7990) and Compex (WLE7002E25) (V-HW-11, send first); bench AW7916 and AW7990 on the R.2 setup (power, mesh stability, DFS); choose the card. Buy nodes, spare card, antennas, USB-C Ethernet adapters | — (card bench: R.2) | box and card choice + rationale recorded (ADR); hardware received; V-HW-9 and V-HW-11 answered |
| R.2 | `x86-bench` platform module: driver of the card via its quirk module (mt7915e for AW7916, mt7996e for AW7990; MT7990 firmware in linux-firmware unconfirmed), pinned linux-firmware, `pcie_aspm=off`, hardware watchdog; mesh24 (forced HE40, patch 301) + mesh5 with ADR-040 settings and patched batman; coverage class one value per node; TX power per formula (configured value = total across chains, beamforming off on mesh) measured with the RF power sensor | R.1, 2.2, 8.1 | 3–4 nodes run a Nix-built image with mesh on both bands; V-NET-14 answered; T33 passes (V-REG-4 is L5, ADR-060); the `wpa_supplicant@` start/stop jobs re-measured on the reference cards with the units' timeouts raised while measuring; `COMMAND_BOUND` re-derived per ADR-208 |
| R.3 | 72 h 802.11s soak on both bands with the chosen card (mt76 watch items: firmware timeouts mt76#690, ASPM panics mt76#886, beaconing mt76#912) | R.2 | 72 h logs + metrics archived; pass = no outage > 5 s, ≤ 1 peer drop per hour per link at stable attenuation, 0 kernel panics, 0 unrecovered firmware hangs; failures recorded under N1 with mitigations applied |
| R.4 | Fast repair on air: T3/T12 with/without `fast_repair` (dead link, degraded link, node crash) | R.2, 2.10 | on-air results vs sim recorded; dead-link reroute p95 ≤ 1.5 s (REQ-NET-07) |
| R.5 | Real ATAK (Android, mobile data off) and iTAK (iPhone) via USB-C Ethernet adapters: T22 on air for Android (EUD sends no IGMP; SA/GeoChat/voice still arrive via the static `usb0` mdb entries; video multicast joined by the viewer node's MediaMTX); iTAK via the CoT TCP endpoint 10.73.255.254:8087 (V-EUD-6); Android reaches node-local unicast services (RTSP, dashboard, Mumla) with mobile data off (V-EUD-5) | R.2, 2.5, 2.6, 2.11 | T22 passes on air with Android; iTAK exchanges SA via the TCP endpoint; V-NET-11, V-EUD-5, V-EUD-6 answered; T31 passes |
| R.6 | DFS on `mesh5` (every node a DFS master): OpenWrt mesh-DFS patches 010/011/012 + 464 (ADR-063), CAC 60 s at boot on the hashed pair, deterministic mesh channel switch, radar injection via mt76 debugfs → the whole mesh moves to the next pair of the hashed sequence together while `mesh24` keeps traffic (T24) | R.2 | T24 passes on air; V-NET-9 answered |
| R.7 | MTU/TLS: MTU 1560 on mesh24/mesh5 (else bat0/br0 1460 + MSS clamp + DHCP option 26); TCP + TLS at 1500 across hops (T25) | R.2 | T25 passes; V-NET-3 answered; MTU choice recorded |
| R.8 | Airtime measurements per frame type and band (beacons, ELP incl. probes, OGM, peering, gossip) via monitor-mode capture, feeding T11 | R.2, 1.4 | measured shares archived; sim airtime and path-loss models calibrated; WP2.9 result re-checked |
| R.9 | *Removed in Rev 2.2 (HE ER-SU → later research, ADR-063; V-NET-10 closed)* | — | — |

### WP3 — SoM gate and platform

| ID | Task | Depends | DoD |
|---|---|---|---|
| 3.1 | Desk research and scoring per the G1 criteria in `06-hardware.md` (mainline DT status on the latest stable kernel, schematics, slot wiring, **PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot, hard criterion; card power via an externally powered riser acceptable (ADR-067)**, Ethernet (must-have), CSI connector, price/stock) | — | filled matrix + recommendation |
| 3.2 | Buy 1 kit + 1 card of the WPR.1 choice (variant matching the slot; PHYTEC phyBOARD: NPD in mini-PCIe X17, its M.2 slot is SDIO/USB only) + externally powered mini-PCIe/M.2 riser + adapters; smoke test (vendor image, Skein mainline kernel, the card enumerates and both bands come up via the riser, USB gadget, CSI pinout vs SDI bridge); ADR superseding ADR-006; order 5 more kits | 3.1, MR | ADR merged; kits ordered |
| 3.3 | Boot chain in Nix: TI firmware, TF-A, OP-TEE, U-Boot with EFI; SD boot | 3.2 | U-Boot prompt from a Nix-built image |
| 3.4 | `linux-skein` for the kit (latest stable kernel per ADR-062 + DT), console, eMMC, Ethernet | 3.3 | NixOS boots to login |
| 3.5 | Image: repart, erofs + verity, systemd-boot + UKI, sysupdate A/B (or RAUC fallback, decide here) | 3.4 | T18 passes on hardware |
| 3.6 | Flashing guide (SD → eMMC), recovery procedure | 3.5 | a second person can flash from the doc |

### WP4 — Radios on the SoM (port WPR results)

| ID | Task | Depends | DoD |
|---|---|---|---|
| 4.1 | Card chosen at WPR.1 on the kit via the powered riser: pinned firmware, PCIe/ASPM settings and quirk module from WPR; mesh24 + mesh5 (802.11s + SAE + patched batman) between 2 kits | 3.4, MR | iperf across 2 kits on both bands; deviations from WPR recorded |
| 4.2 | Stock regdb (IT) + `etsi` channel plan on hardware: `mounting` `ground` \| `uas` (unset → `mesh5` down), hashed DFS pair, CAC 60 s at boot, every node a DFS master, ≤ 27 dBm EIRP via the EIRP formula. No MIMIT enquiry: assumptions A-REG-1..4 apply (ADR-068, `10-risks-open-items.md` §3) | 4.1, 2.2 | `ground` nodes come up on the hashed pair after CAC; a `uas` node runs `mesh24` only; T28 passes on hardware |
| 4.3 | Measurements HW-M1 (power, incl. the card in dual-band operation), HW-M2/M3 (throughput, sensitivity vs attenuation per band) | 4.2, 8.1 | data in `bench/results/`; sim link model updated |

### WP5 — Video

| ID | Task | Depends | DoD |
|---|---|---|---|
| 5.1 | SDI bridge on the kit: decide sourcing (V-HW-7: Capable Robot CR7XG9 / PCBA from Antmicro files / Antmicro open-FPGA SDI-MIPI Video Converter; ADR-067); FFC adapter (BeagleY-AI: Capable Robot 22→50-pin flex CR7EWV, 2 lanes; PHYTEC phyBOARD: custom phyCAM-M adapter); GS2971A + CrossLink loader driver port to TI CSI-RX with UYVY8_1X16 media-bus codes (check chroma byte order) | 3.4 | sourcing decision recorded; raw frames captured from an HDMI→SDI source; V-PLT-6 answered (camera part) |
| 5.2 | Format path: gateware 8-bit 4:2:2 UYVY → Wave5 directly (zero-copy HQ on the latest kernel); capture buffers ≥ 3840×1088 bytes, crop 1080 via S_SELECTION (W5_ENC_RAW_STEP_HEIGHT = 16) | 5.1 | UYVY frames encoded without conversion; ADR only if the path deviates from ADR-064 |
| 5.3 | Wave5 H.264 pipeline with the fixed ladder (ADR-064: HQ default 1080p30 @ 3 Mb/s, option 720p60 @ 3 Mb/s; LQ 640×360 @ 15 fps @ 0.5 Mb/s; GOP 1 s); HW-M6 latency/CPU; LQ scaling on CPU (libyuv NEON: UYVY→I420 + downscale) | 5.2 | 1080p30 H.264 file + measurements incl. libyuv CPU load; V-PLT-6 answered (Wave5 part) |
| 5.4 | `skein-videod`: GStreamer HQ + LQ → mpegtsmux (4 × 188 B per datagram) → udpsink multicast (DSCP CS3, per-node cap; max 2 sources per mesh); node-local MediaMTX RTSP relay (WP2.11) on hardware; one "auto" ATAK/iTAK video entry per source (camera marker via cotd); gossip VideoSource | 5.3, 2.3, 2.6, 2.11 | ffplay/VLC on another node; ATAK and iTAK play the "auto" entry via node-local RTSP (V-VID-2/3) |
| 5.5 | Per-viewer rendition selection on hardware: HQ if the batman path throughput to the source is ≥ 1.5 × HQ bitrate for 10 s, else LQ; switch at keyframes with hysteresis; status JSON with reasons | 5.4, 2.4 | V-VID-6 answered; T6 passes; selection decision tests in CI; T32 passes |
| 5.6 | After v1: port TI's out-of-tree wave5 patches (OPT_CHANGE_PARAM bitrate + force key frame) → adaptive encoder; then the feedback loop returns (path-throughput ceiling, first-hop counters, receiver reports with the gossip HMAC on UDP 5610, queue-delay probes on UDP 5611, rate rule, IDR on new subscriber) | M4 | runtime bitrate change + forced IDR on the pinned kernel; decision-vector tests in CI; T29 passes |

### WP6 — Voice on hardware

| ID | Task | Depends | DoD |
|---|---|---|---|
| 6.1 | NATO 6-pin audio adapter (ADR-066): CM108-class USB audio + low-noise mic preamp (40–60 dB, no DC bias, dynamic mics 5–150 Ω) + earphone amp (10 Ω–1 kΩ) + NATO 6-pin receptacle (U-283/U class; A ground, B speaker, C PTT, D mic); PTT (pin C) → CM108 GPIO via hidraw; 3.3 V current-limited accessory power on pin E or F (V-HW-10), switchable in the dashboard; jumper-selectable U-174 wiring (NATO/aviation, Amphenol, Peltor); buy an in-line PTT (U-94/A or Constant Able NATO) | 3.4 | clean audio loop with a TP-120 headset through the in-line PTT; PTT detected; V-HW-10 answered; T34 passes |
| 6.2 | `skein-pttd` on hardware (GStreamer alsasrc/alsasink on CM108); tones; latency rig (second CM108 loopback) | 6.1, 2.5 | REQ-PTT-08 measured over 3 hops; PTT key-up to TX ≤ 100 ms |
| 6.3 | ATAK Vx multicast interop; confirm payload type/frames | 6.2, 7.1 | T9 passes |
| 6.4 | Mumble via umurmur bridge: Mumla on Android (best-effort), "Mumble (new)" on iPhone (iOS 18+; backup "Wumble – Mumble"; ADR-065) | 6.2, 7.1 | T19 on hardware with Mumla and "Mumble (new)" |

### WP7 — EUD, GNSS and position sharing

| ID | Task | Depends | DoD |
|---|---|---|---|
| 7.1 | USB gadget NCM (configuration 1) + ECM fallback, self-powered (bmAttributes 0xC0); host-side MAC from a 24AA02E48 EUI-48 I²C breakout (globally administered → Android names the link `eth*`), device-side MAC 02:73:00:NN:00:0E; DHCP without options 3/6 unless the EUD default-route toggle is on (then option 3 only); ATAK multicast over `usb0`; iTAK via the CoT TCP endpoint | 3.4, 2.2 | T17 on Android and iPhone; V-EUD-1 answered |
| 7.2 | GNSS: gpsd + PPS (3.3 V, pps-gpio) + chrony; mesh time without GNSS; u-blox NEO-F10T on ArduSimple simpleGNSS Timing (bench nodes) or SparkFun NEO-F10N breakout (cheap prototypes), active L1/L5 antenna | 3.4 | T20 passes |
| 7.3 | Position sharing radio ↔ EUD on hardware: radio GNSS first, EUD self-position when no fix, NMEA GGA+RMC ≥ 1 Hz to the Android EUD on UDP 4349 (ATAK Network GPS); iPhones use their own GPS and get the radio position via radio PLI | 7.1, 7.2, 2.6 | both directions verified with ATAK; radio PLI shown in iTAK |
| 7.4 | EUD setup guide: ATAK/iTAK network inputs/outputs, ATAK Network GPS on UDP 4349, Vx channels, Mumble server; Android: mobile data OFF while using Skein; iTAK: TAK server 10.73.255.254:8087 (TCP); iPhone voice: "Mumble (new)" | 7.1, 7.3, 6.3, 6.4 | guide reviewed by doing it on a fresh phone |

### WP8 — Bench rig (2.4/5 GHz, diplexers)

Per node, card ports 1 and 2 each go through a 2.4/5 GHz diplexer into two separate attenuator networks (one per
band); port 3 (5 GHz RX only) connects directly to the 5 GHz network (AW7916 port map, ADR-067). Bands can be faded
independently (AT-v1 step 10 fades 5 GHz only).

| ID | Task | Depends | DoD |
|---|---|---|---|
| 8.1 | Procure test equipment and conducted rig for 2.4/5 GHz (`06-hardware.md`) incl. ~12 diplexers (~1 dB loss) and hobby-grade programmable attenuators (~EUR 150 each, USB, to 6 GHz) on both band networks (10–16 units ≈ EUR 1.5–2.5k; ADR-067) — start early (lead times) | — | inventory list in `bench/` |
| 8.2 | Assemble rig (diplexers on ports 1–2, one attenuator network per band, port 3 to the 5 GHz network); verify accuracy and isolation of the attenuators on arrival; verify isolation per path and band; measure diplexer loss | 8.1 | isolation and attenuator accuracy report per band |
| 8.3 | `skein-bench` attenuator driver (per-band control); topology library shared with sim scenarios | 8.2, 1.3 | `branch` topology scripted; a 5 GHz-only fade on one link works |

### WP9 — Integration and v1

| ID | Task | Depends | DoD |
|---|---|---|---|
| 9.1 | 6-node conducted tests T2, T3, T5, T6, T11, T12, T15, T22; calibrate sim link models | WP4–8 | results archived; sim vs bench deltas documented |
| 9.2 | `etsi` channel plan on hardware: all `ground` nodes on one hashed DFS pair (CAC 60 s at boot, every node a DFS master); radar → the whole mesh moves to the next pair together while `mesh24` keeps traffic (T24); one node set to `uas` → `mesh5` off, still reachable via `mesh24`; enforcement (T28); portable `ground` nodes in vehicles keep `mesh5` (A-REG-1) | 9.1 | T24 + T28 pass on 6 nodes |
| 9.3 | Per-hop QoS verification (T13, V-NET-6, V-NET-13) and fallback rule if needed | 9.1 | T13 passes |
| 9.4 | Gateway on hardware: two gateways, uplink pull, default route + DNS follow (T23, REQ-NET-13); EUD default-route toggle; WAN input drop | 9.1 | T23 passes (≤ 30 s) |
| 9.5 | Reliability: watchdog (`RuntimeWatchdogSec=30s`, `RebootWatchdogSec=10min`, per-service `WatchdogSec=10s`, `StartLimitBurst=5` in 60 s → reboot); radio firmware hang → `skein-radiod` reloads the card driver via its quirk module (mt7915e / mt7996e / ath12k; max 3 per 10 min, then reboot) (T27); factory reset (triggers: dashboard, `skeinctl`, systemd-boot "factory reset" entry; wipes `/persist` and the containers partition, keeps both root slots); power-pull torture ≥ 50 cycles (T26) | 9.1 | T26 + T27 pass (service recovery ≤ 15 s, radio recovery ≤ 60 s, kernel hang → hardware reset ≤ 60 s); factory reset tested from each trigger |
| 9.6 | AT-v1 dry run → fixes → AT-v1 pass → tag `v1.0` | 9.1–9.5, 5.5, 6.4, 7.4 | signed-off AT-v1 record |
| 9.7 | v1 docs: user guide, build guide, known limitations (incl. operator responsibility for conformity, ADR-068), ranges measured on the WPR and OTA bench per band/mounting/antenna (ADR-052; field ranges in v2) | 9.6 | published in repo |

### WP10 — v2 hardware

| ID | Task | Depends | DoD |
|---|---|---|---|
| 10.1 | Freeze carrier requirements from v1 data (power/thermal of the card chosen at WPR.1, card slot power, 6–8 h runtime = ≤ 8.5 W average on ~70 Wh) | M4 | ADR |
| 10.2 | Schematic (v2 blocks in `06-hardware.md`: card slot with a 3.3 V rail sized for the chosen card (AW7916 ≥ 3 A; AW7990 13.6 W max ≈ 4 A) and thermal design; antennas 2 dual-band SMA (ports 1–2) + 1 SMA for port 3 (5 GHz RX; dual-band antenna acceptable) + 1 GNSS SMA (AW7916 port map); no diplexers unless the card needs them; NATO 6-pin audio front end with the I2S codec (ADR-066); 24AA02E48 on-board (ADR-065); sealed Ethernet field connector (gateway WAN) + debug) + review checklist | 10.1 | review passed |
| 10.3 | Layout, DFM, PCBA order (3–5 boards) | 10.2 | boards received |
| 10.4 | Bring-up per block; DT; `carrier-reva` platform | 10.3 | all blocks pass bring-up checklist |
| 10.5 | Enclosures, antennas, PRC-148/152 battery interface reusing the community design (ADR-067: mattronix battery-board, CERN-OHL-W-2.0; OpenMANET enclosure twist-lock mechanics, CC BY-NC 4.0 → ask the authors for a licence compatible with CERN-OHL-S, reference only until granted), knobs + LED service (`skein-uid` crate; volume knob held at power-on = factory reset) | 10.4 (licence request: —) | handheld + vehicle/tripod units assembled; licence status of the reused mechanics recorded |
| 10.6 | USB-PD EUD charging with configurable limit | 10.4 | REQ-EUD-03 passes on Android + iPhone |
| 10.7 | Runtime (handheld 6–8 h) and boot tests; field trials F1–F5 | 10.5, 10.6 | M6 report |

### Later phases
L1 RoIP/LMR (CM108-based, AllStarLink-style) · L2 ATAK plugin (radio status/control) · L3 Bluetooth (BLE config, BT headset) ·
L4 BLOS mesh-over-IP (batman over WireGuard + VXLAN; the Ethernet gateway itself is v1, ADR-043) ·
L5 US profiles `fcc` and `ham-us` (values in ADR-068; incl. V-REG-9).
After v1 (scheduled): WP5.6 adaptive video encoder (TI wave5 runtime bitrate/force-IDR patches).
Unscheduled candidates: video decode/HDMI output, IPv6 mesh services, HE ER-SU long links (research, ADR-063),
hardware LQ scaler (mainline-compatible VPAC path or open-FPGA scaler, ADR-064).

## 3. First tasks (start here)

Hardware-free, in order:
1. **WP0.1 → WP0.2 → WP0.4** (repo, flake on NixOS 26.11 with the latest stable kernel, pinned batman-adv release, CI, `etsi` profile + mounting assertions).
2. **WP1.1 → WP1.2** (simhost with the wmediumd fork and a 5-node static dual-band mesh) — first visible result.
3. **WP2.1 → WP2.2** (common crate and radiod replacing the static scripts).
4. **WP1.3 → WP1.4 → WP1.5** (scenarios with Mininet-WiFi models, airtime accounting, 50 nodes).
5. **WP2.10** (fast-repair patch + sim validation).

In parallel (long lead / independent):
- **WPR.1 vendor document requests** (V-HW-11: EU DoC + EN 301 893 master-DFS + EN 300 328 reports from AsiaRF for AW7916/AW7990 and Compex for WLE7002E25) — send first.
- **WP3.1** SoM desk research (incl. PCIe Gen3 lane reachability; card power via riser).
- **WP8.1** order test equipment and rig parts (incl. diplexers and programmable attenuators).
- **WPR.1** x86 bench box + card decision and purchase.

## 4. Working agreements
- Every task ends with: code + tests + docs updated + CI green.
- A failed assumption (any "verify" item or A-REG assumption) gets recorded in `10-risks-open-items.md` and, if it changes a decision, a new ADR.
- Keep the simulator, the x86 bench and the SoM nodes on the same modules (only `skein.platform` differs); no platform-specific forks of service logic.
