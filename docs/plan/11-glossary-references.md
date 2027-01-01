# 11 — Glossary and References

## Glossary

| Term | Meaning |
|---|---|
| 802.11ah / HaLow | Wi-Fi in sub-1 GHz bands (US 902–928 MHz, EU 863–868 MHz), long range. **Dropped in Rev 2** (ADR-037, ADR-054); appears only in superseded ADRs |
| 802.11s | IEEE Wi-Fi mesh standard; Skein uses its peering/security only (`mesh_fwding=0`) |
| A-REG-1..4 | Regulatory assumptions recorded instead of a MIMIT enquiry (ADR-068; list in `10-risks-open-items.md` §3): portable `ground` node in a vehicle allowed (1), hash-per-mesh selection is uniform (2), weather-radar pairs may be excluded (3), PNRF matches EU 2022/179 as amended (4) |
| A/B update | Two root slots; update writes the inactive one; boot counting falls back on failure |
| AC_VO / AC_VI / AC_BE / AC_BK | Wi-Fi WMM access categories: voice, video, best effort, background |
| Accessory power | 3.3 V current-limited supply on the NATO 6-pin pin used by the PRC-152 (E or F, V-HW-10), switchable in the dashboard; powers active in-line PTTs such as the Constant Able NATO (ADR-066) |
| Adaptivity | EN 300 328 requirement that 2.4 GHz wideband equipment senses the channel before transmitting; Skein relies on the certified card's CSMA/CA (V-HW-11) |
| ADR | Architecture Decision Record (`02-decisions.md`) |
| AGPL | GNU Affero General Public License v3 |
| AIMD | Additive increase, multiplicative decrease; shape of the video rate loop (+100 kb/s steps, × 0.7 on congestion). Not in v1 (fixed bitrate ladder, ADR-064); returns with the adaptive encoder (WP5.6) |
| alfred | batman-adv companion daemon for distributing small data blobs mesh-wide; evaluated and rejected for gossip (ADR-046) |
| AM67A | TI Sitara SoC: 4× Cortex-A53, C7x DSP/MMA (4 TOPS), Wave5 codec, PCIe Gen3 x1 |
| Anycast service IP | 10.73.255.254, configured on `br0` of every node; ARP and IP for it are dropped on `bat0` by the nftables bridge filter, so it never crosses the mesh. Each node serves its own EUD there: RTSP :8554, CoT TCP :8087, NTP :123, dashboard :80, Mumble :64738; phones use the same addresses on every node (ADR-065) |
| AQL | Airtime Queue Limits in mac80211 (reduces Wi-Fi bufferbloat); active by default on mt7915e together with airtime fairness |
| AT-v1 | v1 acceptance test (`01-scope-requirements.md` §7) |
| ATAK / iTAK | Android / iOS Team Awareness Kit apps (maps, PLI, chat, video) |
| ath12k | Linux driver for Qualcomm Wi-Fi 7 chips (QCN9274 family); drives the WLE7002E25 candidate; little 802.11s field history (ADR-061) |
| AW7916 | AsiaRF MT7916 cards: AW7916-NPD (mini-PCIe; 5 GHz 3T3R, 2 spatial streams) and AW7916-AED (M.2 A/E-key 3052; 5 GHz 2T3R, third chain RX-only). 3 IPEX: ports 1–2 carry 2.4/5/6 GHz, port 3 is 5/6 GHz RX only. FCC grant has no 5250–5725 MHz (no certified DFS). Provisional reference card; the card is chosen at WPR.1 (ADR-061, ADR-067) |
| AW7990 | AsiaRF AW7990-NPD/AED Wi-Fi 7 card (MT7990 + MT7976CN, mt76 `mt7996` driver); FCC TKZAW7990-AED includes 5260–5320 and 5500–5720 MHz with DFS reports; 8.7 W typical, 13.6 W max (~4 A at 3.3 V); 3 IPEX; firmware in linux-firmware unconfirmed; card candidate for WPR.1 (ADR-061) |
| Babel | Distance-vector routing protocol (RFC 8966, `babeld`). Rejected for Skein (needs per-node prefixes or per-client host routes, plus a multicast forwarder such as nrlsmf); possible inter-cloud protocol beyond ~50 nodes (ADR-051, ADR-137) |
| batman-adv | Linux kernel L2 mesh routing module; B.A.T.M.A.N. V is its throughput-metric algorithm. Skein carries one local patch (fast repair, ADR-038) |
| BCF / MM8108 (historical) | Morse Micro HaLow chip and its board configuration file; referenced only by superseded ADR-004 |
| BLOS | Beyond line of sight (e.g. via satellite/cellular) |
| CAC | Channel Availability Check: listen period before using a DFS channel. 60 s at every boot before `mesh5` transmits; 10 min on the weather-radar pairs 116+120 / 124+128, which Skein does not use (A-REG-3). wpa_supplicant mesh does a normal CAC (no background/zero-wait DFS) |
| CDC-ECM / CDC-NCM | USB Ethernet device classes (ECM: older; NCM: efficient). Skein's gadget: NCM in configuration 1 + ECM fallback; iOS accepts NCM, ECM reported working on iPhone 15 Pro (ADR-065) |
| CERN-OHL-S | Strongly reciprocal open hardware licence |
| CM108 | USB audio chip with GPIO, used for ham radio-over-IP interfaces |
| CORE / EMANE | Network emulators (Common Open Research Emulator; Extendable Mobile Ad-hoc Network Emulator). Mentioned as alternatives only; Skein uses hwsim + wmediumd (ADR-049) |
| CoT | Cursor on Target: TAK message format (XML; Skein uses TAK protobuf on the mesh, XML fallback) |
| CoT TCP streaming endpoint | Plain-TCP CoT server on every node at 10.73.255.254:8087 (`skein-cotd`): bridges mesh SA 239.2.3.1:6969 and GeoChat 224.10.10.1:17012 ↔ TCP clients, republishes the client's own CoT to the mesh groups, no echo back to the sender. iTAK always uses it (configured as a TAK server); also available to ATAK (ADR-065) |
| CSI-2 | MIPI camera serial interface |
| DAT | batman-adv Distributed ARP Table |
| DBDC | Dual-band dual-concurrent: one card (MT7916) operating 2.4 GHz and 5 GHz at the same time (`mesh24` + `mesh5`) |
| DFS | Dynamic Frequency Selection: radar detection obligations on some 5 GHz channels |
| DFS master | Device that performs CAC, in-service radar monitoring and channel moves. Under EN 301 893 every ad-hoc/mesh node on a DFS channel is a master; in Skein every `ground` node is a DFS master on `mesh5` (ADR-055) |
| Diplexer | Passive filter that splits one antenna port into a 2.4 GHz and a 5 GHz path (~1 dB loss); used in the conducted rig on card ports 1–2 so each band has its own attenuator network |
| DSCP | Differentiated Services Code Point (IP header QoS field) |
| DSCP CS6 / AF41 / CS3 / CS1 | Skein QoS classes (ADR-041): CS6 (48) voice → UP 6 / AC_VO; AF41 (34) SA → UP 4 / AC_VI; CS3 (24) video → UP 3 / AC_BE; CS1 (8) bulk → UP 1 / AC_BK. batman re-derives priority from DSCP precedence at every hop |
| Dual-watch | Monitoring two talkgroups at once |
| EIRP / ERP | Effective radiated power relative to isotropic / dipole antenna. Skein sets tx_total = min(requested, card max, max EIRP − antenna gain + feed loss); mt76's configured value is the total across chains |
| ELP | Echo Location Protocol: batman V neighbour discovery and link probing |
| ELP probe | Unicast probe packets batman V sends to idle neighbours to estimate throughput (2 × 200 B per idle neighbour per ELP interval; cannot be disabled in stock batman) |
| EN 300 328 / EN 301 893 / EN 300 440 | ETSI harmonised standards for 2.4 GHz wideband data equipment / 5 GHz RLAN / short range devices (incl. 5725–5875 MHz, not used by Skein) |
| ETSI | European Telecommunications Standards Institute (EU radio standards) |
| EUD | End-user device (phone/tablet running ATAK/iTAK, Mumble) |
| EUI-48 / 24AA02E48 | EUI-48: globally unique 48-bit MAC address. Microchip 24AA02E48: I²C EEPROM with a factory-programmed EUI-48; source of the globally administered host-side USB gadget MAC (Android manages the link as `eth*` only with such a MAC). Small I²C breakout on v1 eval kits, on-board on the v2 carrier (ADR-065) |
| Eval kit / EVK | Vendor development board carrying the SoM |
| Fast repair | Skein's local batman-adv patch (ADR-038, module parameter `fast_repair`), Part A only: route comparison uses min(stored OGM path throughput, current link throughput of the neighbour), the latter forced to 0 as soon as the neighbour is dead. Part B (immediate router re-selection on neighbour death) was dropped for loop risk |
| Fixed bitrate ladder | v1 video encoding (ADR-064): HQ per source setting (default 1080p30 @ 3 Mb/s, option 720p60 @ 3 Mb/s) and LQ 640×360 @ 15 fps @ 0.5 Mb/s, GOP 1 s, H.264 only; used because mainline wave5 cannot change bitrate or force a keyframe at runtime. Viewers get HQ or LQ by per-viewer selection; the adaptive encoder returns in WP5.6 |
| Fresnel zone | Ellipsoid around the line of sight that must be mostly clear for full signal |
| G1 | Decision gate: SoM choice (after MR). The Rev 1 gate G2 ("stock batman sufficient?") was replaced by WP2.10 |
| GeoChat | ATAK chat over multicast |
| Gossip | Skein's mesh-wide node metadata protocol (`skein-gossipd`, ADR-046) |
| Gossip HMAC / HKDF | 16-byte truncated HMAC-SHA256 over the whole gossip packet (prefix + envelope with empty mac, ADR-060); key = HKDF-SHA256(mesh passphrase, salt = mesh ID, info "skein-gossip-v1"); integrity/authentication only, no encryption |
| `gw_mode` | batman-adv gateway mode: `server` on nodes with an Ethernet uplink, `client` elsewhere; batman selects a gateway per node (ADR-043) |
| Gray-zone link | Link that passes small broadcasts but fails data — causes route flapping |
| GS2971A | Semtech 3G-SDI receiver/deserializer |
| Hashed channel selection | `mesh5` 40 MHz pair chosen from the allowed pairs (100+104, 108+112, 132+136) by a hash of the mesh ID: all nodes of a mesh pick the same pair, different meshes spread uniformly; after radar the mesh moves to the next pair of the same hashed sequence (ADR-055) |
| HE40 | 802.11ax (HE) operation on a 40 MHz channel (e.g. `mesh24` on channels 1+5); forced on 2.4 GHz with OpenWrt patch 301, ignoring the 20/40 coexistence fallback (V-NET-14) |
| HE ER-SU | 802.11ax extended-range single-user PPDU: more robust preamble for long links at low MCS; 20 MHz only. Dropped from v1 (on mt76 only via debugfs `fixed_rate` per peer, which disables rate adaptation); WPR.9 removed; later research (ADR-063) |
| hwsim | `mac80211_hwsim`, Linux simulated Wi-Fi radios (Skein: native 2.4 + 5 GHz radios). Radar simulation via debugfs `dfs_simulate_radar` needs hwsim `channels=1` (no channel contexts) |
| IGMP / MLD | Multicast group membership protocols (IPv4 / IPv6) |
| IGMP querier | Node that sends periodic IGMP queries so bridge snooping learns members; enabled on every Skein node, one active per mesh by election; no MLD queries, as `br0` has no IPv6 (ADR-180) |
| In-line PTT | Push-to-talk box between a headset (U-174/U) and the radio's NATO 6-pin connector: e.g. U-94/A (passive, wired for ~150 Ω dynamic NATO mics) or DISCO32 Constant Able NATO (powered, auto dynamic/electret sensing, needs accessory voltage ≥ 3.3 V) (ADR-066) |
| libyuv | NEON-optimised image conversion and scaling library; Skein v1 uses it on the CPU for the LQ rendition (UYVY→I420 + downscale, ADR-064) |
| LibreMesh | OpenWrt-based community mesh firmware; pattern of batman-adv clouds interconnected by Babel |
| LTS | Long-term-support kernel. Skein tracks the latest stable kernel instead, pinned per release (ADR-062, supersedes the LTS choice in ADR-011) |
| MANET | Mobile ad-hoc network |
| MCS | Modulation and coding scheme (data rate index) |
| MediaMTX | RTSP media server; on every node it serves `rtsp://10.73.255.254:8554/skein-<S>` to the local EUD and joins the HQ or LQ multicast group of source S (per-viewer rendition selection: HQ if the path throughput to S is ≥ 1.5 × HQ bitrate for 10 s, switch at keyframes with hysteresis; ADR-064) |
| Mesh-under / route-over | Multi-hop forwarding below the IP link, so that the mesh is one IP link (mesh-under, as batman-adv), or in the IP layer (route-over) (RFC 6606 §3; ADR-137) |
| `mesh24` / `mesh5` | Skein's 802.11s interfaces on 2.4 GHz (batman primary hard interface, on every node incl. `uas`) and 5 GHz (DFS channel plan, `ground` nodes only) |
| `mesh_nolearn` | mac80211 mesh parameter (NL80211_MESHCONF_NOLEARN, upstream since Linux 5.9) that avoids HWMP multi-hop path discovery towards direct neighbours; wpa_supplicant does not set it, so `skein-radiod` sets it over nl80211 after the join, an action of its plan (with `mesh_fwding=0`, ADR-063, ADR-210) |
| MIMIT | Ministero delle Imprese e del Made in Italy: Italian ministry responsible for radio frequency matters. Not consulted (ADR-068); see A-REG-1..4 |
| Mininet-WiFi | Wi-Fi network emulator built on mac80211_hwsim + wmediumd; Skein ports its mobility/propagation models and packages its wmediumd fork (ADR-049, ADR-063) |
| MLA | batman-adv multicast listener announcements: nodes announce their multicast listeners so batman can deliver only to subscribers |
| Mounting | Node setting `mounting` = `ground` \| `uas` (default unset, must be chosen; ADR-055). `ground` (handheld, worn, tripod relay, portable node carried inside a vehicle): `mesh24` + `mesh5` on the DFS channel plan. `uas` (drone-mounted): `mesh5` off (UAS use not permitted in 5470–5725 MHz), `mesh24` only. Unset: `mesh24` runs, `mesh5` down, dashboard banner |
| MPEG-TS | MPEG transport stream (video container for UDP) |
| MPEG-TS continuity counter | 4-bit per-PID counter in each 188-byte TS packet; gaps reveal packet loss (used in video receiver reports) |
| MPU5 | Persistent Systems' MANET radio; reference product |
| MSS clamping | Rewriting the TCP MSS option so segments fit the path MTU (gateway WAN; fallback if bat0 < 1500) |
| MT7916 | MediaTek Wi-Fi 6 DBDC chip (2.4 + 5 GHz; 6 GHz capable, unused); mainline since Linux 5.18 (PCI 14c3:7906) |
| mt76 / mt7915e | Linux driver family for MediaTek Wi-Fi; the `mt7915e` module drives MT7915 and MT7916 (firmware `mt7916_wm`/`wa`/`rom_patch`(/`eeprom`) from linux-firmware, pinned) |
| mt7996 / mt7996e | mt76 driver (`mt7996e` module) for MediaTek Wi-Fi 7 chips incl. the MT7990 of the AW7990 candidate; one of Skein's per-driver quirk modules (ADR-063) |
| Multi-access link | RFC 4903 §4.1 link model: multiple nodes, including zero or more routers, with any number of layer 2 devices in the middle; link-local broadcast and multicast reach every interested node, and no TTL is decremented between them. Skein's mesh is one (ADR-137) |
| Multi-link subnet | One subnet prefix spread over several links joined by routers; RFC 4903 §4.1: "A multi-link subnet model should be avoided." (ADR-137) |
| Multicast router port | Bridge port with `multicast_router` = 2 (permanent): receives all multicast regardless of IGMP. Not used on `usb0` (batman would request all routable multicast at every EUD node); static mdb entries instead |
| Mumble / umurmur | Open voice chat protocol / lightweight server. iPhone client in v1: App Store app "Mumble (new)" (iOS 18+; backup "Wumble – Mumble"); Android: Mumla best-effort (ADR-065) |
| NATO 6-pin (U-283/U, U-329/U, U-229/U) | Military audio accessory connector of AN/PRC-148/152: U-283/U-class panel receptacle on the radio/adapter accepting U-329/U (6-pin) and U-229/U (5-pin) plugs. Pinout: A ground, B speaker, C PTT (to ground), D mic; E/F non-standard (accessory power on E or F, V-HW-10). Skein's audio interface (ADR-066) |
| Non-occupancy period | 30 min during which a channel where radar was detected must not be used; afterwards Skein returns `mesh5` to the first pair of the hashed sequence |
| nrlsmf | NRL Simplified Multicast Forwarding daemon (RFC 6621, flooding-based); would be needed for multicast with Babel |
| OGM | Originator Message: batman's periodic route advertisement, flooded mesh-wide |
| On-link prefix | A prefix whose addresses a host reaches without a router; an IPv4 host decides it by its subnet mask (RFC 1122 §3.3.1.1). RFC 5889 §3/§4 allow one on an ad hoc interface where connectivity can be assumed. Skein's is `10.73.0.0/16` (ADR-137) |
| OpenMANET | Open-source HaLow + 802.11s + batman-adv MANET (OpenWrt 24.10 + Go daemon `openmanetd`); analysed for Rev 2, ideas reused, no compatibility (ADR-051) |
| ORIGDIFF | `BATADV_OGM_MAX_ORIGDIFF` (5): stock batman switches to a worse neighbour only after that many newer OGM seqnos (failover up to 5 × `orig_interval`); fast repair avoids this wait by forcing a dead neighbour's link throughput to 0 |
| OSM | Open Standard Module (solder-down SoM form factor) |
| PLI | Position Location Information |
| PNRF | Italian national frequency allocation plan (Piano Nazionale di Ripartizione delle Frequenze) |
| PPS | Pulse-per-second timing output from GNSS |
| PRC-148/152 | Military handheld radios whose battery packs the MPU5 (and Skein v2) use |
| PTT | Push-to-talk |
| RDNSS | Recursive DNS server option of IPv6 router advertisements (RFC 8106); only in ADR-180's dual-stack sketch |
| Receiver report | Per-second report from each video subscriber node to the source (continuity-counter loss %, max inter-arrival gap, path throughput) on UDP 5610. Dropped from v1; may return with the adaptive encoder (WP5.6, ADR-064) — not used in v1 (ADR-064); may return with the adaptive encoder (WP5.6) |
| RED | EU Radio Equipment Directive 2014/53/EU. No modular approval: whoever puts the final equipment into service is responsible for conformity; conformity assessment is permanently out of Skein's scope (ADR-033, ADR-068) |
| REUSE | FSFE specification for machine-readable licensing |
| RIO | Route information option of IPv6 router advertisements (RFC 4191): a route to a prefix without a default route; only in ADR-180's dual-stack sketch |
| RoIP / LMR | Radio over IP / land mobile radio |
| RTP / RTCP | Real-time transport protocol / its control protocol |
| SAE | Simultaneous Authentication of Equals (WPA3 password authentication) |
| SDI (3G-SDI) | Serial digital interface for professional video (1080p60 over coax) |
| `skein-ism` (historical) | Planned custom regdb for outdoor 5150–5250 MHz; dropped in Rev 2.1 — v1 uses the stock upstream regdb (ADR-060) |
| skb->priority | Linux packet priority; 256–263 encode 802.1d user priority directly |
| SoM | System-on-module (SoC + RAM + storage + PMIC on a small board) |
| SRD | Short Range Device (ETSI EN 300 440); the 5725–5875 MHz SRD band is not used by Skein (ADR-055) |
| Static mdb entry | Permanent bridge multicast database entry; Skein adds them on `usb0` for ATAK SA 239.2.3.1, GeoChat 224.10.10.1 and the node's primary + secondary TG groups, so the EUD receives them without sending IGMP (V-NET-11) |
| Talkgroup (TG) | A PTT channel; one multicast group in Skein |
| TP-120 / TJT-120 | Nexus military audio connector family: TP-120 is the headset plug (U-174/U); the TJT-120 jack is superseded by the NATO 6-pin receptacle (ADR-066) |
| TPC | Transmit Power Control (5 GHz); Linux/mt76 has none, so `mesh5` uses the no-TPC limit of 27 dBm EIRP (1 W − 3 dB) |
| TT | batman-adv Translation Table (which client MACs live behind which node) |
| U-174/U | 4-contact military headset plug (mic high/low, earphone high/low), no PTT; wiring variants (NATO/aviation, Amphenol, Peltor) are jumper-selectable on Skein's adapter; headsets connect through an in-line PTT (ADR-066) |
| UAS | Unmanned aircraft system (drone); a drone-mounted node uses `mounting` = `uas` |
| UKI | Unified Kernel Image (kernel + initrd + cmdline in one EFI binary) |
| ULA | IPv6 unique local address, `fd00::/8` with a pseudo-random 40-bit Global ID (RFC 4193); only in ADR-180's dual-stack sketch, as Skein runs IPv4 only |
| Uniform DFS selection rule | EU 2022/179 (as amended by 2022/2307) requirement that the DFS mechanism selects every available channel with the same probability (near-uniform spread of loading); Skein meets it with hashed channel selection (assumption A-REG-2) |
| Vx | ATAK voice plugin (multicast RTP mode and Mumble mode) |
| Wave5 | Chips&Media video codec IP in AM67A (H.264/H.265); mainline driver has no runtime bitrate change or forced keyframe (fixed bitrate ladder in v1, ADR-064) |
| Wave Relay | Persistent Systems' proprietary MANET routing |
| WLE7002E25 | Compex mPCIe card (WLTE7002E25 = M.2 3052 variant) with QCN6224/QCN9274, `ath12k` driver; FCC TK4WLE7002E25 with a "Master DFS" test report; 8 W max; 2 U.FL (dual-band); needs Compex-only `board.bin`/`regdb.bin`; card candidate for WPR.1 (ADR-061) |
| wmediumd | Userspace medium simulator for hwsim (SNR, loss, interference) |
| wmediumd fork | Mininet-WiFi fork of wmediumd (`ramonfontes/wmediumd`, branch `mininet-wifi`) with the wserver socket for runtime updates (SNR_UPDATE, ERRPROB_UPDATE, POSITION_UPDATE, …); packaged in Nix for `skein-sim`, since upstream wmediumd has no runtime link updates (ADR-063) |
| WMM | Wi-Fi Multimedia QoS |
| WPR | Work package "x86 RF bench": 3–4 x86 mini PCs with Wi-Fi cards (AW7916 provisional; card chosen at WPR.1) running the Skein modules, before G1 (ADR-050, ADR-061); exit milestone MR |
| x86-bench | `skein.platform` value for WPR bench nodes |
| Yggdrasil | Encrypted IPv6 overlay mesh routing; rejected (no IPv4, no multicast, always encrypted, TCP per hop) (ADR-051) |

## References

Reference product and routing background
- MPU5 specifications — https://persistentsystems.com/mpu5-specs
- Persistent radio modules — https://persistentsystems.com/radio-modules/
- Wave Relay MANET — https://persistentsystems.com/wave-relay-manet/
- Patent US20090046714A1 / US7839791 — https://patents.google.com/patent/US20090046714A1/en
- Patent US7839791B2 (expires 2028-11-08) — https://patents.google.com/patent/US7839791B2/en
- Patent US8626948B2 (continuation, expires 2028-07-18) — https://patents.google.com/patent/US8626948B2/en
- Awerbuch, Holmer, Rubens, "The Medium Time Metric" — https://doi.org/10.1007/s11036-005-4477-x
- "The Pulse Protocol: Mobile Ad hoc Network Performance Evaluation" — https://doi.org/10.1109/wons.2005.33
- MPU5 reverse-engineering blog (speculative) — https://medium.com/@ens.sryldz/persistent-systems-mpu5-reverse-engineering-5c4a2353f23f

Radios
- AsiaRF AW7916-NPD (mini-PCIe) — https://asiarf.com/product/wi-fi-6e-mini-pcie-module-mt7916-aw7916-npd/
- AsiaRF AW7916-AED (M.2 A/E-key) — https://asiarf.com/product/wi-fi-6e-m-2-ae-key-module-mt7916-aw7916-aed/
- AsiaRF AW7916 FCC grant (FCC ID TKZAW7916-NPD; AED added) — https://fccid.io/TKZAW7916-NPD
- AsiaRF AW7990 FCC grant (FCC ID TKZAW7990-AED) — https://fccid.io/TKZAW7990-AED
- Compex WLE7002E25 FCC grant (FCC ID TK4WLE7002E25) — https://fccid.io/TK4WLE7002E25
- AsiaRF MT7915 mini-PCIe module (Rev 1 candidate) — https://asiarf.com/product/wifi-6-11ax-dbdc-1800mbps-mini-pcie-module/
- mt76 driver — https://github.com/openwrt/mt76
- mt76 issues cited in N1 — https://github.com/openwrt/mt76/issues/690 , https://github.com/openwrt/mt76/issues/886 , https://github.com/openwrt/mt76/issues/912
- linux-firmware (MediaTek blobs) — https://git.kernel.org/pub/scm/linux/kernel/git/firmware/linux-firmware.git/tree/mediatek

x86 RF bench (WPR)
- Protectli VP2430 hardware overview — https://kb.protectli.com/kb/vp2430-hardware-overview
- Protectli VP2430 component compatibility — https://kb.protectli.com/kb/vp2430-component-compatibility

Mesh networking
- batman-adv (kernel source, `net/batman-adv/`) — https://github.com/torvalds/linux/tree/master/net/batman-adv
- batman-adv `bat_v_ogm.c` (router selection, `BATADV_OGM_MAX_ORIGDIFF`) — https://github.com/torvalds/linux/blob/master/net/batman-adv/bat_v_ogm.c
- batctl manual — https://downloads.open-mesh.org/batman/manpages/batctl.8.html
- batman-adv multicast packet type patches (2023) — https://lists.openwall.net/netdev/2023/11/15/256
- Half-duplex penalty RFC (unmerged, 2023) — https://lore-kernel.gnuweeb.org/batman/09c086e5e68055e52d1f92ba17d0e921084107e7.1695904299.git.repk@triplefau.lt/T/
- OpenWrt hostapd patches (mesh DFS 010/011/012/013, mesh OBSS 464, mesh noscan 300/301, `mcast_rate` 460/463; ADR-063, ADR-084) — https://github.com/openwrt/openwrt/tree/main/package/network/services/hostapd/patches
- alfred README — https://raw.githubusercontent.com/open-mesh-mirror/alfred/main/README.rst
- OpenMANET repositories — https://github.com/OpenMANET
- OpenMANET documentation — https://openmanet.github.io/docs/
- Babel — https://www.irif.fr/~jch/software/babel/ ; babeld manual — https://www.irif.fr/~jch/software/babel/babeld.html ; RFC 8966 — https://www.rfc-editor.org/rfc/rfc8966
- AREDN: Babel routing protocol — https://docs.arednmesh.org/en/latest/arednHow-toGuides/babel.html
- nrlsmf — https://github.com/USNavalResearchLaboratory/nrlsmf
- LibreMesh — https://libremesh.org/
- Yggdrasil — https://yggdrasil-network.github.io/

IP link model (IETF, batman-adv; ADR-137)
- RFC 4903, Multi-Link Subnet Issues (the multi-access link model, §4.1) — https://www.rfc-editor.org/rfc/rfc4903
- RFC 5889, IP Addressing Model in Ad Hoc Networks — https://www.rfc-editor.org/rfc/rfc5889
- RFC 6606 (mesh-under and route-over, §3) — https://www.rfc-editor.org/rfc/rfc6606
- RFC 6621, Simplified Multicast Forwarding — https://www.rfc-editor.org/rfc/rfc6621
- RFC 1122 (a host's on-link decision, §3.3.1.1) — https://www.rfc-editor.org/rfc/rfc1122 ; RFC 2132 (DHCP subnet mask option, §3.3) — https://www.rfc-editor.org/rfc/rfc2132
- RFC 9119, Multicast Considerations over IEEE 802 Wireless Media — https://www.rfc-editor.org/rfc/rfc9119
- RFC 7181 (OLSRv2), RFC 6130 (NHDP), RFC 3442 (classless static routes, DHCP option 121) — https://www.rfc-editor.org/rfc/rfc7181 , https://www.rfc-editor.org/rfc/rfc6130 , https://www.rfc-editor.org/rfc/rfc3442
- IETF AUTOCONF working group (concluded 2012-03-06; RFC 5889 is its only RFC) — https://datatracker.ietf.org/wg/autoconf/about/
- IETF MANET working group, minutes of August 1997 (routing as a layer 3 function) — https://www.ietf.org/ietf-ftp/ietf/manet/manet-minutes-97aug.txt
- batman-adv kernel documentation — https://docs.kernel.org/networking/batman-adv.html
- batman-adv FAQ, "How do I announce IP subnets using batman-adv?" — https://www.open-mesh.org/doc/batman-adv/Faq.html#how-do-i-announce-ip-subnets-using-batman-adv

Prior art (L2 vs L3; ADR-137)
- Persistent Systems, Cloud Relay architecture — https://persistentsystems.com/solutions/cloud-relay-architecture/
- Silvus Technologies, "Introduction to MANET" — https://silvustechnologies.com/why-silvus/technology/introduction-to-manet/
- Rajant InstaMesh — https://rajant.com/technology/instamesh
- Doodle Labs, "Supported Networking Modes" (archived 2026-05-19; the live page needs a login) — http://web.archive.org/web/20260519125304/https://techlibrary.doodlelabs.com/supported-networking-modes
- TrellisWare Barrage Relay — https://www.trellisware.com/advanced-capabilities/barrage-relay/
- Freifunk Gluon v2025.1 release notes — https://github.com/freifunk-gluon/gluon/blob/main/docs/releases/v2025.1.rst ; PR #3105 — https://github.com/freifunk-gluon/gluon/pull/3105 ; issue #959 — https://github.com/freifunk-gluon/gluon/issues/959
- l3roamd — https://github.com/freifunk-gluon/l3roamd ; mmfd — https://github.com/freifunk-gluon/mmfd
- LibreMesh, "What is LibreMesh?" — http://libremesh.org/what-is-libremesh.html
- AREDN release notes (4.26.1.0) — https://github.com/aredn/aredn/blob/main/RELEASE_NOTES.md ; node administration guide (LAN) — https://docs.arednmesh.org/en/latest/arednGettingStarted/node_admin.html ; "Introducing A New Network Protocol" — https://www.arednmesh.org/content/introducing-new-network-protocol (the Babel page is under Mesh networking)
- Meridian Trellis architecture (§4, §7.2, §8.7) — https://github.com/ifHoncho/trellis-core/blob/main/docs/architecture.md
- R. R. Price, J. A. McHuen, "Enabling Enhanced Company Operations (ECO): An Analysis of Tactical Communication Requirements and Solutions for a Marine Corps Company and Below", NPS master's thesis, September 2009 — http://hdl.handle.net/10945/4634

Regulatory
- ETSI EN 300 328 (2.4 GHz wideband) — https://www.etsi.org/deliver/etsi_en/300300_300399/300328/
- ETSI EN 301 893 (5 GHz RLAN) — https://www.etsi.org/deliver/etsi_en/301800_301899/301893/
- ETSI EN 300 440 (short range devices) — https://www.etsi.org/deliver/etsi_en/300400_300499/300440/
- Commission Implementing Decision (EU) 2022/179 (5 GHz WAS/RLAN) — https://eur-lex.europa.eu/eli/dec_impl/2022/179/oj
- Commission Implementing Decision (EU) 2022/2307 (amends 2022/179; WAS/RLAN in road vehicles; Annex Tables 1–3 are the basis of the `etsi` channel plan, ADR-055) — https://eur-lex.europa.eu/eli/dec_impl/2022/2307/oj/eng
- Commission Implementing Decision (EU) 2021/1067 (5945–6425 MHz WAS/RLAN) — https://eur-lex.europa.eu/eli/dec_impl/2021/1067/oj
- Radio Equipment Directive 2014/53/EU (RED; conformity stance, ADR-068) — https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32014L0053
- wireless-regdb `db.txt` — https://git.kernel.org/pub/scm/linux/kernel/git/wens/wireless-regdb.git/tree/db.txt

Simulation
- mac80211_hwsim — https://wireless.docs.kernel.org/en/latest/en/users/drivers/mac80211_hwsim.html
- wmediumd — https://github.com/bcopeland/wmediumd
- wmediumd Mininet-WiFi fork (branch `mininet-wifi`, runtime updates via wserver) — https://github.com/ramonfontes/wmediumd/tree/mininet-wifi
- Mininet-WiFi — https://github.com/intrig-unicamp/mininet-wifi

Compute
- TI AM67A — https://www.ti.com/product/AM67A
- TI Wave5 docs (AM67) — https://software-dl.ti.com/jacinto7/esd/processor-sdk-linux-am67/latest/exports/docs/linux/Foundational_Components_Multimedia_wave5.html
- PHYTEC phyCORE-AM67x — https://www.phytec.com/product/phycore-am67x/ ; phyBOARD kit — https://www.phytec.com/product/phyboard-am67x-development-kit/
- TQ TQMa67xx — https://www.ti.com/tool/TQ-3P-SOM-TQMA67XX ; STKa67xx — https://www.tq-group.com/en/products/tq-embedded/cpu-families/arm-architecture/stka67xx/
- Ezurio Carbon AM67 — https://www.ezurio.com/system-on-module/osm-som/carbon-am67-som

Hardware (audio, EUD, GNSS, battery)
- U-229 connector family (Crypto Museum; NATO 5/6-pin audio accessories) — https://cryptomuseum.com/crypto/usa/u229/
- Microchip 24AA02E48 (EUI-48 EEPROM) datasheet — https://ww1.microchip.com/downloads/en/DeviceDoc/20002124G.pdf
- ArduSimple simpleGNSS Timing (u-blox NEO-F10T) — https://www.ardusimple.com/product/simplegnss-timing/
- mattronix battery-board (PRC-148/152 battery interface, KiCad, CERN-OHL-W-2.0) — https://github.com/mattronix/battery-board

Video and voice
- Antmicro SDI→MIPI CSI-2 bridge — https://github.com/antmicro/sdi-mipi-bridge
- GStreamer `rtpjitterbuffer` — https://gstreamer.freedesktop.org/documentation/rtpmanager/rtpjitterbuffer.html
- ATAK Vx multicast interop notes (OpenMANET) — https://openmanet.github.io/docs/comms/atak-voice-plugin
- TAK-XVoice (Mumble + multicast bridge reference) — https://github.com/TX-TAK/TAK-XVoice
- "Mumble (new)" iOS client (App Store) — https://apps.apple.com/us/app/mumble-new/id6834530022

Historical (HaLow, dropped in Rev 2)
- Morse Micro MM8108 datasheet — https://docs.morsemicro.com/datasheets/mm8108-datasheet
- Gateworks GW16167 — https://trac.gateworks.com/wiki/expansion/gw16167
- Morse EU band restrictions discussion — https://community.morsemicro.com/t/eu-band-restrictions-for-halow/782
