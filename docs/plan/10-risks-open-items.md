# 10 — Risks and Open Items

## 1. Risk register

Impact/Likelihood: H/M/L. Review at every milestone; close or re-rate.
Revision 2 adds N1–N11 (N12 added in Rev 2.1, N13–N17 in Rev 2.2); carried risks keep their original R-IDs; closed
risks are listed in §1.3.

### 1.1 New risks (Revisions 2–2.2)

| ID | Risk | I | L | Mitigation / fallback | Watch in |
|---|---|---|---|---|---|
| N1 | mt76 MT7916 802.11s stability on both bands: SAE, firmware timeouts (mt76#690), ASPM panics (mt76#886), beaconing (mt76#912) | H | M | 72 h soak early on the x86 bench; pin linux-firmware; `pcie_aspm=off`; hardware watchdog + driver reload | WPR.3, WP4.1 |
| N2 | EU 5 GHz DFS on every node: all `ground` nodes are DFS masters on one `mesh5` pair in 5470–5725 MHz; CAC 60 s at every boot (`mesh5` unavailable meanwhile); radar events move the whole mesh (30-min non-occupancy); CEPT notes DFS may be unreliable in motion, so moving nodes may cause extra channel moves; wpa_supplicant mesh does a normal CAC (no background/zero-wait DFS) and without the mesh-DFS patches a radar hit can split the mesh; the EU uniform-selection rule is assumed met (A-REG-2, A-REG-3) | H | H | Hashed uniform selection: pair chosen from 100+104 / 108+112 / 132+136 by a hash of the mesh ID, next pair from the same hashed sequence so nodes converge; OpenWrt hostapd patches identified (ADR-063): 010 (mesh: allow DFS channels), 011 (deterministic channel on channel switch), 012 (HANDLE_DFS for mesh channel switch), 464 (mesh OBSS check), verified on air (V-NET-9); `mesh24` carries the mesh during CAC, radar moves and when no pair is available (dashboard alarm); T24 | WPR.6, WP4.2, WP9.2 |
| N3 | Range/NLOS loss without HaLow; EU 2.4 GHz limited to 100 mW EIRP, 5 GHz to 500 mW EIRP (no TPC) | H | H | Measure and publish ranges per band/mounting/antenna on WPR and the OTA bench in v1, in the field in v2 (ADR-052); elevated tripods; antenna gain within EIRP; HE ER-SU dropped from v1 (later research, ADR-063) | WP4.3, WP9.7, WP10.7 |
| N4 | Listener-aware multicast without deliberate flooding: groups missing where EUDs/apps do not send IGMP; residual flooding of oversized EUD-originated packets (e.g. CoT > 932 B at 50 nodes) | H | M | Static bridge mdb entries on `usb0` (SA, GeoChat, primary + secondary TGs); every node joins ATAK SA/GeoChat and its TGs; IGMP querier (no IPv6 on the mesh, ADR-180); video multicast groups joined by the viewer node's MediaMTX (ADR-064); video MPEG-TS at 4 × 188 B per datagram fits batman's multicast packet type up to 79 subscriber nodes; batman's multicast packet type for every packet that fits, mesh-wide only while every node announces it (ADR-171: hard interfaces ≥ 1280 B, radiod refuses less); T22 in sim and on air; residual flooding measured in T7 | WP2.6, WPR.5, WP9.1 |
| N5 | Fast-repair patch correctness (wrong router choice, transient loops) and carry burden across batman-adv upgrades. Scope reduced to Part A: Part B was dropped because echoed OGMs from downstream neighbours can look like alternatives and create transient loops (batman V OGMs carry no previous-hop field) | M | M | Part A only (dead neighbour's link throughput forced to 0 at once); sim churn tests + loop checks; `fast_repair` module parameter; batman release pinned in WP0.2; if dead-link reroute p95 > 1.5 s: lower `elp_interval` on `mesh5`, then `orig_interval` 500 ms (re-check T11) | WP2.10, WPR.4 |
| N6 | Power/thermal of the MT7916 in dual-band operation (5–9 W); v2 handheld runtime 6–8 h (≤ 8.5 W average on ~70 Wh) at risk | H | M | Measure early (WPR, HW-M1); card power compared in the WPR.1 card decision (AW7990: 8.7 W typical, 13.6 W max); thermal pad; temperature metrics | WPR.1, WP4.3, WP10.1 |
| N7 | 2.4 GHz congestion/interference; HE40 occupies half the band | M | H | Channel-busy monitoring; per-profile width override | WP2.4, WP9.1 |
| N8 | Single card = single point of failure for both bands | M | M | Hardware watchdog; per-band health and firmware-hang detection in `skein-linkd`; `skein-radiod` reloads the card driver via its quirk module (max 3 per 10 min, then reboot) | WP2.4, WP9.5 |
| N9 | Regulatory: stock regdb IT entry matches the EU rules (ADR-060); EN 300 328 adaptivity compliance; `mounting` misdeclared by the operator; Italian transposition of EU 2022/179 as amended by 2022/2307 assumed to match (A-REG-4); EU RED (2014/53/EU) has no modular approval: whoever puts the final equipment into service is responsible for conformity | M | M | Conformity assessment permanently out of scope (ADR-033 reaffirmed, ADR-068); operators remain responsible (stated in the v1 docs); vendor EU DoC + test reports requested (V-HW-11); Nix assertions + runtime validation (T28); dashboard confirmation; pre-flight checklist | WP0.4, WP2.7, WPR.1, WP9.2, WP9.7 |
| N10 | OpenMANET converging on the same design (Raven board: CM4 + MM8108 + MT7915; MT7915 mesh in 1.9) | M | H | Differentiate: reliability, rigor, multicast, SDI video, voice features | — |
| N11 | AW7916 spec discrepancies (IPEX count 3 vs 5, AED size 3052, current 3–3.5 A) | L | H | IPEX count (3) and AED size (M.2 3052) confirmed from the FCC report (V-HW-8 closed); current measured on arrival (V-HW-9) | WPR.1, WP3.2 |
| N12 | A portable DFS-master `ground` node inside a moving road vehicle may count as an "installation in road vehicles", which in 5470–5725 MHz is allowed only as a slave under a fixed master (≤ 200 mW) | H | M | Accepted: assumption A-REG-1 (not an installation in road vehicles → allowed as `ground`; MIMIT not consulted, ADR-068); rating kept; fallback if the assumption proves wrong: `mesh5` off while in vehicles (a `uas`-like setting: `mesh24` only) | WP9.2 |
| N13 | Wi-Fi card not certified for DFS: the AW7916 FCC grant has no 5250–5725 MHz (no certified DFS operation); no public EU DoC / EN 301 893 / EN 300 328 v2.2.2 report | H | M | Card decision at WPR.1 with vendor docs (V-HW-11); alternatives AW7990 (FCC grant incl. 5260–5320 and 5500–5720 MHz with DFS reports) and WLE7002E25 ("Master DFS" test report); software driver-agnostic (ADR-061, ADR-063) | WPR.1 |
| N14 | Android requires mobile data off: Android keeps the USB Ethernet link as a non-default network, so unicast to node-local services (RTSP video, dashboard, Mumla) needs mobile data off | M | H | Documented operating procedure (mobile data OFF while using Skein) in the EUD guide; V-EUD-5 | WPR.5, WP7.4 |
| N15 | iPhone voice depends on a single-developer app ("Mumble (new)"; the official Mumble iOS app is unmaintained since 2017) | M | M | Backup "Wumble – Mumble" (iOS 26.5+) | WP6.4 |
| N16 | Wave5 runtime bitrate change / forced IDR not in mainline (bitrate read only at STREAMON; no FORCE_KEY_FRAME control) → no adaptive encoder in v1 | L | H | Fixed bitrate ladder + per-viewer HQ/LQ selection (ADR-064); port TI's out-of-tree patches later (WP5.6) | WP5.3, WP5.6 |
| N17 | Latest-kernel churn (ADR-062): out-of-tree batman-adv + fast-repair patch, Skein's cfg80211 patches (ADR-109, ADR-131, ADR-160) and mac80211_hwsim patches (ADR-088, ADR-139, ADR-164), wpa_supplicant patches and Wave5 firmware must keep up with each mainline release | M | M | CI builds the next kernel early; kernel pinned per Skein release; a new series fails `checks.kernel-config` until bumped deliberately (ADR-082); 7.3 → 7.4 re-checked and bumped (ADR-170) | WP0.2, WP2.10 |

### 1.2 Carried risks

| ID | Risk | I | L | Mitigation / fallback | Watch in |
|---|---|---|---|---|---|
| R4 | Video path: SDI bridge driver port to TI CSI-RX (Antmicro's GS2971A driver is out-of-tree; port to UYVY8_1X16); no mainline VPAC scaler for the LQ rendition; Wave5 enablement on AM67A; Wave5 1088-line alignment (W5_ENC_RAW_STEP_HEIGHT = 16); no runtime bitrate/IDR control (N16) | H | M | Gateware outputs 8-bit 4:2:2 UYVY → Wave5 directly on the latest kernel (zero-copy HQ); capture buffers ≥ 3840×1088 bytes, crop 1080 via S_SELECTION; LQ on CPU (libyuv NEON: UYVY→I420 + downscale); fixed ladder (ADR-064); hardware scaler only with a mainline-compatible path (TI VPAC MSC needs TIOVX vendor firmware + an out-of-tree kernel patch; open-FPGA scaler candidate); vendor kernel only as last resort | WP5 |
| R5 | SDI bridge hardware availability; CrossLink gateware needs proprietary Lattice Diamond | M | M | Buy 2 bridges early or have PCBA built from Antmicro files; keep prebuilt bitstream; document toolchain | WP5.1 |
| R7 | AM67A SoM mainline maturity (DT, U-Boot EFI); no candidate eval kit confirms ≥ 3 A at 3.3 V on its card slot (TQ MBa67xx mPCIe: 1.1 A max; PHYTEC/Ezurio not published) | M | M | Card powered through an externally powered mini-PCIe/M.2 riser; G1 criterion = PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot (ADR-067); G1 scoring weights mainline at 35 %; RAUC/FIT fallback; vendor kernel pinned temporarily | WP3 |
| R10 | iPhone: USB Ethernet gadget acceptance (V-EUD-1); iTAK plays only RTSP/RTSPS/RTMPS (no UDP multicast) and has no external/network GPS input; iOS voice client from a single developer (N15) | H | M | NCM in configuration 1 + ECM fallback (WP7.1); iTAK always via the node-local CoT TCP endpoint 10.73.255.254:8087 (V-EUD-6) and node-local RTSP video (V-VID-3, V-VID-6); iPhones use their own GPS, the radio position arrives via radio PLI; voice via "Mumble (new)" (iOS 18+; backup Wumble) | WPR.5, WP7.1, WP5.4, WP6.4 |
| R11 | Android: ATAK multicast over USB Ethernet with no default gateway (EUD default-route toggle off by default); link named `eth*` only with a globally administered host-side MAC; unicast to node-local services needs mobile data off (N14) | M | L | Host-side MAC from a 24AA02E48 EUI-48 EEPROM (ADR-065); ATAK input/output config; static mdb entries on `usb0`; operating procedure: mobile data OFF (EUD guide, V-EUD-5); test early | WPR.5, WP7.1, WP7.4 |
| R12 | ATAK Vx multicast codec parameters undocumented; plugin updates may break interop | M | M | Verify PT/frame size; adapt pttd; pin plugin version in guide | WP6.3 |
| R13 | Simulator fidelity (hwsim/wmediumd native 2.4/5 GHz, ported Mininet-WiFi models, dynamic SNR) → tuning to an unrealistic model | M | M | Calibrate with x86 bench (WPR.8) and rig data (WP9.1); treat sim as relative comparison tool | WP1, WPR.8, WP9.1 |
| R14 | Scope breadth for one person (BSP, kernel drivers, a carried batman patch, media, RF lab, PCB) | H | H | v1 on eval kits; reuse-first software (ADR-048, ADR-081); strict ordering; time-box investigations; ask vendors/communities | all |
| R15 | No management auth → anyone with mesh access (or an attached EUD) could reconfigure radios; gateways expose an Ethernet WAN port | M | M | Lab-only; controlled test sites; banner; SAE always on in v1; gateway WAN input dropped (established/related only), no WAN→mesh forwarding; revisit before wider use | WP2.7, WP2.2, WP9.4 |
| R16 | Patent exposure (Wave Relay mechanisms: overhearing-based link costing, overhearing shortcut advertisements, safe-sequence tags) | M | L | Do not implement these until expiry: US7839791 2028-11-08, US8626948 (continuation) 2028-07-18; US only, no EP/WO family → no EU/Italian rights (V-PAT-1 closed); fast repair is not one of them; airtime metric is academic prior art | — |
| R17 | Operator selects the wrong profile or mounting (e.g. a drone-mounted node left as `ground`, transmitting on `mesh5` where UAS use is not permitted) | M | M | `mounting` unset by default (`mesh5` down + dashboard banner until chosen); confirmation dialog; profile + mounting shown in the dashboard header; gossip profile-mismatch warning; pre-flight checklist | WP2.7, WP9.2 |
| R18 | Firmware blob redistribution terms (MediaTek, TI) incompatible with public images | M | L | Check licences; pin linux-firmware; if needed, fetch at build time with explicit acceptance | WPR.2, WP3.3 |
| R19 | Thermal: MT7916 card in shield boxes/enclosures | M | M | Heatsinks, fans on bench, temperature metrics, throttling alarms | WP8.2 |
| R20 | Conducted rig isolation insufficient (diplexers into two per-band attenuator networks) → invalid results | M | M | Minimum TX power, fixed pads, shield boxes, port 3 (5 GHz RX only) wired to the 5 GHz network, accuracy/isolation of the hobby-grade attenuators verified on arrival, isolation check per band before every run | WP8.2 |
| R21 | Volatile logs hide field failures | L | M | Laptop recorder mandatory during tests; reconsider persistence for v2 | WP9 |
| R22 | batman-adv version or fast-repair patch skew between nodes | L | L | Release pinned in WP0.2 + patch in the flake; mixed versions unsupported | WP2.10 |
| R23 | PRC-148/152 adapter/cup availability; third-pin function | M | M | Reuse the community design (ADR-067): mattronix battery-board (KiCad, CERN-OHL-W-2.0: battery-side fuse; radio-side P-FET reverse polarity + 5 mΩ shunt + INA226) and the OpenMANET enclosure twist-lock mechanics (CC BY-NC 4.0 → licence request to the authors for CERN-OHL-S compatibility; reference only until granted); source early in v2 | WP10.5 |
| R24 | LGA/OSM assembly if a solder-down SoM wins G1 | M | L | PCBA service with X-ray inspection | WP10.3 |

### 1.3 Closed in Revision 2

| ID | Risk | Reason |
|---|---|---|
| R1 | MM8108 802.11s mesh is beta | HaLow removed from the project (ADR-037) |
| R2 | EU HaLow limits make HaLow marginal in Italy | HaLow removed (ADR-037); EU HaLow mesh found practically unusable |
| R3 | EU 5 GHz DFS (CAC, radar-triggered channel switches in mesh) | Superseded by N2 (DFS on every `ground` node with hashed per-mesh channel selection, ADR-055) |
| R6 | MT7915/MT7916 power breaks handheld runtime | Superseded by N6 (dual-band MT7916, 6–8 h target, ADR-052) |
| R8 | Stock batman control overhead > 10 % on HaLow | HaLow removed; overhead verified by T11 against 2.4/5 GHz budgets (WP2.9, WPR.8) |
| R9 | skb priority not preserved on batman forwarding hops | Replaced by the DSCP precedence design (ADR-041); verified by T13 (WP9.3) |

## 2. Verification list (facts to confirm)

Status starts "open". Close by linking evidence (commit, capture, document) in the repo.
Closed items are listed in §2.8; regulatory assumptions that replace verification items are in §3.

### 2.1 Platform
| ID | Item | Needed by |
|---|---|---|
| V-PLT-3 | U-Boot EFI + systemd-boot boot counting on the chosen SoM | WP3.5 |
| V-PLT-6 | J722S camera (CSI-RX) + Wave5 on the latest kernel on the chosen kit | WP5.1 (camera), WP5.3 (Wave5) |

### 2.2 Networking
| ID | Item | Needed by |
|---|---|---|
| V-NET-3 | MTU 1560 on `mesh24`/`mesh5` with mt76 (else bat0/br0 1460 + MSS clamp + DHCP option 26) | WPR.7 |
| V-NET-6 | DSCP class → UP → WMM AC preserved on every batman hop (capture) | WP9.3 |
| V-NET-8 | Peer suppression with SAE/user MPM (`MESH_PEER_REMOVE`, rssi threshold, plink block) | WP2.4 |
| V-NET-9 | Mesh-DFS OpenWrt hostapd patches identified (010, 011, 012, 464): packaged in Nix on wpa_supplicant 2.12.2 (ADR-084; CAC and peering on a DFS pair shown in the `wpa-supplicant` VM test); CAC at boot on every node; on radar the whole mesh moves to the next pair of the hashed sequence without splitting | WPR.6 |
| V-NET-11 | Permanent bridge mdb entries on `usb0` (SA, GeoChat, primary + secondary TGs) + batman MLA behaviour | WPR.5 |
| V-NET-13 | WMM AC used on air by batman control frames (OGM/ELP, `TC_PRIO_CONTROL`) (capture) | WP9.3 |
| V-NET-14 | Forced HE40 on 2.4 GHz with patch 301 (mesh noscan, 20/40 coexistence fallback ignored): behaviour and effect on neighbours — test T33 | WPR.2 |

### 2.3 Regulatory
| ID | Item | Needed by |
|---|---|---|
| V-REG-4 | Runtime loading/switching of a custom signed regulatory.db (`skein-ham`) via firmware path + `iw reg reload` — needed only in L5 (ADR-060) | L5 |
| V-REG-9 | CEPT reciprocity in the US for the owner's Italian licence: eligibility, privileges, ID format | L5 |
| V-REG-16 | `ham-us` `uas` (airborne) operation under Part 97 | L5 |
| V-REG-17 | A4 at L5: `skein-config` keeps a `uas` node's `mesh5` down whatever a profile's table says, while 05 §6.1 (`fcc`) allows `uas` and `nix/lib/profiles-l5.nix` sets `uas.mesh5 = true`; the L5 ADR decides which governs (#312) | L5 |
| V-REG-18 | A zero CAC (`dfs = true`, `cacS = 0`, `ham-us` "DFS kept as a courtesy"): valid, or refused by the profile type; the L5 ADR decides (#312) | L5 |
| V-REG-19 | TX power set before the join (ADR-193): on mt7915e and mt7996e, the quirk module's path (per wiphy or per interface) reaches the firmware before the first beacon; MT7916 under mt7915e has one wiphy per band; until it closes, mt7915e's path reads `Unverified` and no band starts on the card (ADR-211) | WPR.2 |

### 2.4 Simulator
None open (V-SIM-2 closed in Rev 2.2).

### 2.5 Hardware
| ID | Item | Needed by |
|---|---|---|
| V-HW-3 | SDI bridge FFC ↔ kit CSI connector compatibility (lanes, pinout, I2C, power) | G1 |
| V-HW-7 | SDI bridge sourcing: Capable Robot CR7XG9 / PCBA from Antmicro files / Antmicro open-FPGA SDI-MIPI Video Converter (source, price, stock) | WP5.1 |
| V-HW-9 | WPR mini PC slot power and fit | WPR.1 |
| V-HW-10 | Accessory-power pin (E vs F), voltage and current on the PRC-152 NATO 6-pin connector — test T34 | WP6.1 |
| V-HW-11 | Vendor documents for AW7916, AW7990 and WLE7002E25: signed EU DoC + EN 301 893 (master DFS) + EN 300 328 v2.2.2 reports, incl. antenna gain limits and adaptivity (merges V-REG-8 and V-REG-13) | WPR.1 |

### 2.6 EUD / applications
| ID | Item | Needed by |
|---|---|---|
| V-EUD-1 | iPhone acceptance of our NCM (configuration 1) + ECM gadget; interface behaviour without router | WP7.1 |
| V-EUD-5 | Android with mobile data off reaches node-local unicast services over USB (RTSP, dashboard, Mumla) — test T31 | WPR.5 |
| V-EUD-6 | iTAK CoT TCP streaming to 10.73.255.254:8087 over USB — test T31 | WPR.5 |
| V-VID-2 | ATAK plays the node-local RTSP stream from the camera marker's `__video` URL | WP5.4 |
| V-VID-3 | iTAK plays RTSP from the `b-m-p-s-p-loc` camera marker | WP5.4 |
| V-VID-6 | ATAK and iTAK play the node-local RTSP "auto" entry; HQ↔LQ switch at keyframes — test T32 | WP5.5 |
| V-PTT-1 | Vx multicast: RTP payload type, Opus frame size, channels — bench capture of Vx; receiver tolerant (ignore PT, Opus decoder reads the TOC at 48 kHz) | WP6.3 |

### 2.7 Patents
None open (V-PAT-1 closed in Rev 2.2; US exposure until 2028, R16).

### 2.8 Closed in Revisions 2, 2.1 and 2.2

| ID | Item | Reason |
|---|---|---|
| V-PLT-4 | `morse_driver` source location, licence, kernel compatibility | HaLow removed (ADR-037) |
| V-PLT-5 | Morse S1G hostap/wpa_supplicant fork | HaLow removed |
| V-NET-1 | S1G channel/bandwidth/MCS and 802.11s options with Morse's wpa_supplicant | HaLow removed |
| V-NET-4 | `morse_driver` station info | HaLow removed |
| V-NET-7 | Morse statistics (duty cycle, airtime) from userspace | HaLow removed |
| V-REG-1 | ETSI duty-cycle class for 802.11ah mesh points | HaLow removed |
| V-REG-2 | Morse firmware enforcement of EU duty cycle in mesh mode | HaLow removed |
| V-REG-3 | Italian amateur allocation in 5650–5850 MHz | `ham-it` dropped permanently (ADR-039): no 40 MHz channel |
| V-REG-5 | Mapping profiles to `morse_driver` country/BCF | HaLow removed |
| V-REG-6 | Italy: 915–921 MHz SRD implementation | HaLow removed |
| V-REG-7 | US 33 cm regional restrictions | HaLow removed |
| V-REG-12 | SRD 5725–5875 MHz with 40 MHz OFDM under EN 300 440 | SRD band not used (Rev 2.1 channel plan, ADR-055) |
| V-SIM-1 | hwsim S1G band with 802.11s and rate control | HaLow removed; native 2.4/5 GHz hwsim (ADR-049) |
| V-HW-2 | Kit M.2 E-key carries USB (for HaLow) | HaLow removed |
| V-HW-5 | HaLow monitor mode for captures | HaLow removed (closure confirmed in Rev 2.1) |
| V-PLT-1 | Mainline kernel version and AM67A/J722S DT + Wave5 + CSI-RX enablement | Rev 2.2: the latest stable kernel has the AM67A/J722S DT, the wave5 node + driver and CSI-RX; BeagleY-AI camera overlays from 7.3; kernel policy = latest stable (ADR-062) |
| V-PLT-2 | nixpkgs stable release name/branch at bootstrap | Rev 2.2: NixOS 26.11 "Zokor" (`nixos-26.11`; `linuxPackages_latest` = 7.3 at time of writing; supported to 2027-06-30) |
| V-NET-2 | `iw set distance` / coverage class support in mt76 (mt7915e, MT7916) | Rev 2.2: supported on mt7915e; applies to both bands of the card (max of the two), only ACK/CCA timeouts change; one value per node (ADR-063) |
| V-NET-5 | AQL on mt7915e (MT7916) | Rev 2.2: AQL + airtime fairness active by default on mt7915e (ADR-063) |
| V-NET-10 | HE ER-SU usable in 802.11s on mt76 (20 MHz only) | Rev 2.2: only via debugfs `fixed_rate` per peer (disables rate adaptation, 20 MHz only) → dropped from v1; WPR.9 removed; later research (ADR-063) |
| V-NET-12 | `mesh_nolearn` support in upstream wpa_supplicant/mac80211 | Rev 2.2: upstream in mac80211 (NL80211_MESHCONF_NOLEARN, Linux ≥ 5.9); wpa_supplicant does not set it → radiod sets it via `iw` after join (ADR-063) |
| V-REG-8 | Antenna gain limits for the certified card; gain of the bundled antennas | Rev 2.2: merged into V-HW-11 (AW7916 FCC grant: max certified antenna gain 5 dBi, dipole) |
| V-REG-10 | mt76 txpower semantics (total vs per chain, nss delta) for the EIRP formula | Rev 2.2: configured value is the total across chains (mt76 subtracts the path delta); txpower = EIRP limit − antenna gain (+ feed loss); beamforming off on mesh (ADR-063) |
| V-REG-11 | Italian transposition (PNRF) of EU 2022/179 as amended by 2022/2307 | Rev 2.2: MIMIT not consulted → assumption A-REG-4 (ADR-068) |
| V-REG-13 | EN 300 328 adaptivity of the AW7916 (certificates) | Rev 2.2: merged into V-HW-11 |
| V-REG-14 | Uniform channel selection: weather-radar pairs; hash-per-mesh selection | Rev 2.2: MIMIT not consulted → assumptions A-REG-2, A-REG-3 (ADR-068). The selection itself is uniform: χ² tests over 60 000 mesh IDs in `skein-config` (ADR-078, S1.05) |
| V-REG-15 | Portable DFS-master `ground` node inside a moving road vehicle | Rev 2.2: MIMIT not consulted → assumption A-REG-1; N12 accepted (ADR-068) |
| V-SIM-2 | wmediumd runtime SNR updates (upstream vs fork) | Rev 2.2: upstream wmediumd has no runtime link updates → Mininet-WiFi fork (`ramonfontes/wmediumd`, branch `mininet-wifi`, wserver socket) packaged (ADR-063); runtime updates shown by the VM test `wmediumd` (S1.11) |
| V-HW-1 | Eval-kit/SoM PCIe slot supplies 3.3 V ≥ 3 A for the MT7916 | Rev 2.2: no candidate confirms it (TQ MBa67xx mPCIe 1.1 A max; PHYTEC/Ezurio not published) → externally powered riser; G1 criterion changed; PHYTEC phyBOARD mini-PCIe X17 is wired to PCIe Gen3 (ADR-067) |
| V-HW-4 | Nexus TJT-120 / U-174/U pinout and headset mic types | Rev 2.2: U-174/U has 4 contacts (mic high/low, earphone high/low), no PTT; NATO 6-pin A ground, B speaker, C PTT, D mic; low-impedance dynamic mics (ADR-066) |
| V-HW-6 | u-blox L1/L5 module/breakout choice with PPS | Rev 2.2: NEO-F10T on ArduSimple simpleGNSS Timing (bench), SparkFun NEO-F10N breakout (cheap prototypes); PPS 3.3 V → pps-gpio (ADR-067) |
| V-HW-8 | AW7916 IPEX count (3 vs 5) and band sharing; AED 3052 size | Rev 2.2 (FCC report): 3 IPEX; ports 1–2 carry 2.4/5/6 GHz, port 3 is 5/6 GHz RX only; AED is M.2 3052 (ADR-067) |
| V-EUD-2 | Android names gadget link `eth*` with globally administered MAC | Rev 2.2: Linux usbnet names the link `usb%d` with a locally administered MAC; Android 13/14 EthernetTracker manages only `eth\d` (Android 15: `(usb\|eth)\d+`, OEM-dependent) → globally administered host-side MAC from a 24AA02E48 (ADR-065) |
| V-EUD-3 | Maintained iOS Mumble client in the App Store | Rev 2.2: "Mumble (new)" (v1.5.2, 2026-12-03; iOS 18+; single developer); backup "Wumble – Mumble" (iOS 26.5+); iPhone minimum iOS 18 (ADR-065) |
| V-EUD-4 | iTAK accepts NMEA on UDP 4349 (external position input) | Rev 2.2: iTAK has no external/network GPS input → iPhones use their own GPS; ATAK Network GPS default port 4349 confirmed (ADR-065) |
| V-VID-1 | Wave5 encoder input pixel formats in mainline | Rev 2.2: packed 4:2:2 (UYVY/YUYV) input from 7.2 → UYVY accepted directly; 1080 rounds to 1088 (ADR-064) |
| V-VID-4 | Wave5 runtime bitrate change and forced IDR via V4L2 controls | Rev 2.2: not in mainline (bitrate read only at STREAMON; no FORCE_KEY_FRAME) → fixed ladder in v1; TI patches ported later (WP5.6, ADR-064) |
| V-VID-5 | Node-local multicast → unicast relay to the EUD if iTAK cannot join multicast | Rev 2.2: superseded by node-local RTSP (MediaMTX on the anycast service IP, ADR-064, ADR-065) |
| V-SA-1 | Rendering of CoT type `a-f-G-U-U-S-R` in ATAK/iTAK | Rev 2.2: valid type (2525C SFGPUUSR, "radio unit"); iTAK rendering checked on the bench in the V-VID-6/V-EUD-6 runs |
| V-PAT-1 | Expiry of US7839791 / US8626948 | Rev 2.2: US7839791 expires 2028-11-08 (fees fully paid), US8626948 (continuation) 2028-07-18; US only, no EP/WO family (ADR-068; R16) |

## 3. Assumptions (Revision 2.2)

MIMIT is not consulted (ADR-068). These assumptions replace V-REG-11/14/15 and the MIMIT enquiry; if one proves
wrong, record it here and, if it changes a decision, in a new ADR.

| ID | Assumption | Replaces | Affects |
|---|---|---|---|
| A-REG-1 | A portable DFS-master `ground` node carried inside a moving road vehicle is not an "installation in road vehicles" → allowed as `ground` | V-REG-15 | N12, WP9.2 |
| A-REG-2 | Hash-per-mesh uniform selection over 100+104 / 108+112 / 132+136 satisfies the EU uniform-probability / near-uniform-loading DFS rule | V-REG-14 | N2 |
| A-REG-3 | The weather-radar pairs 116+120 / 124+128 may be excluded | V-REG-14 | N2 |
| A-REG-4 | Italy's transposition (PNRF) matches EU 2022/179 as amended by 2022/2307 | V-REG-11 | N9 |
