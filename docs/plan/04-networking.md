# 04 — Networking

## 1. How MPU5 / Wave Relay does it (and what we take from it)

Sources: Persistent Systems spec sheets and "Wave Relay MANET" page; founders' papers (Awerbuch, Holmer, Rubens:
"Medium Time Metric" 2004/2006, "Pulse Protocol" 2004/2005, Rubens' thesis 2007); patents US7839791 and US8626948.

| Aspect | Wave Relay (public evidence) | Skein equivalent |
|---|---|---|
| Layer | L2 "distributed switch": attached Ethernet/IP devices see one LAN; IPv4/IPv6; integrated DHCP | batman-adv `bat0` bridged with the EUD port; IPv4 only (ADR-180); per-node DHCP; optional gateways (§11) |
| Metric | Minimise **airtime** ("channel time") per packet: path cost = Σ per-hop medium time incl. MAC overhead and retries; route and modulation chosen jointly | batman V throughput metric (min of links, ½ penalty on same-interface forwarding) — coarser; fast-repair Part A uses the current first-hop link throughput, 0 for a dead neighbour (§6); `skein-linkd` adds gray-zone control |
| Link estimation | Per-packet PHY/MAC feedback; promiscuous overhearing with per-rate loss statistics; temporal decay of metrics; route metrics piggybacked on data headers; overhearing node advertises shortcut | ELP broadcast + unicast probes to idle neighbours + mac80211/mt76 expected throughput; EWMA. No overhearing (patents, below). Stock batman switches routes only on OGM reception; the local fast-repair patch reacts to dead neighbours (§6, ADR-038) |
| Scalability | Pulse heritage: one cheap spanning structure + fine-grained tracking only where flows exist; "local changes do not have network-wide impact"; claims ≈ 1600-node single network | Every node floods OGMs every interval → O(N²) control traffic; 1 s timers; control airtime per band ≤ 10 % typical / ≤ 20 % dense, checked by T11 (§12); beyond ≈ 50 nodes: separate batman clouds (§17) |
| Multicast | "Advanced multicast algorithms", subscriber-aware, multicast→unicast where better | batman listener-aware multicast only: the multicast packet type (one ACKed frame per next hop, carrying the destinations behind it) for every packet that fits 1280 B, ACKed unicast copies to ≤ 16 subscriber nodes only for larger ones; no deliberate flooding (ADR-042, ADR-171, §8) |
| PHY | OFDM BPSK–64QAM, 5/10/20 MHz channels, SISO–3x3 MIMO (MRC/STBC/SM), ≈ 150 Mbps TCP @ 20 MHz, 4–10 W, licensed L/S/C bands; single channel, one radio per node | One dual-band Wi-Fi card (provisional reference AW7916 / MT7916, Wi-Fi 6; final choice at WPR.1, ADR-061), two bands: 2.4 GHz HE40 (≤ 20 dBm EIRP in EU) + 5 GHz HE40 on a DFS channel (≤ 27 dBm EIRP in EU); 2–3 chains; ISM/RLAN spectrum only |
| Extras | Per-flow choice among multiple L3 gateways; Cloud Relay (mesh over any IP); OTA rekey/key-zero; network-wide firmware/APK push; node entry < 1 s | Multiple simultaneous gateways, selected per node by batman (§11); mesh-over-IP later (L4); updates via USB-C; node entry target 5 s excl. DFS CAC (REQ-NET-11) |

Takeaways:
1. MPU5's radio is 802.11n-class OFDM; its edge is **power, MIMO, narrow channels, licensed spectrum and routing
   quality**. The 2008 patent describes Atheros Wi-Fi chipsets in promiscuous mode. (A 2026 blog claims AD9361 +
   Zynq; its author had no hardware — unverified.)
2. Skein cannot match power/spectrum legally. It can approach the routing behaviour (fast repair, gray-zone control,
   listener-aware multicast) and it has **two bands on every node**: cross-band forwarding avoids batman's
   half-duplex penalty, which a single-channel MPU5 cannot do.
3. Biggest structural difference: Wave Relay keeps control overhead local; batman-adv does not. At 2.4/5 GHz rates
   OGMs are cheap, but beacons and ELP probes are not negligible in dense clusters (§12).

**Patent caution (not legal advice):** overhearing-based link costing, overhearing-node shortcut advertisements and
"safe-sequence" loop-freedom tags are claimed in US7839791 (expires 2028-11-08) and US8626948 (continuation, expires
2028-07-18); US only, no EP/WO family, so no EU/Italian rights (ADR-068, risk R16). Do not implement those
mechanisms before expiry. The airtime metric itself is published academic work. The fast-repair patch
(§6) is none of these mechanisms, so the patents do not block WP2.10.

## 2. What we learned from OpenMANET and the batman-adv source

OpenMANET (github.com/OpenMANET) is an open-source HaLow + 802.11s + batman-adv MANET: OpenWrt 24.10 + Go daemon
`openmanetd`, Raspberry Pi/CM4 + Morse MM6108/MM8108, ≈ 2 maintainers, deployments of ≤ ≈ 6 nodes. It is converging
on a similar design (Raven board CM4 + MM8108 + MT7915; MT7915 mesh in 1.9 — risk N10). Skein has **no OpenMANET
compatibility** (wire or mesh); only ideas are reused (ADR-051).

### 2.1 Findings that changed the plan

| Finding | Evidence | Consequence for Skein |
|---|---|---|
| Stock batman V switches next hop **only on OGM reception**; switching to a worse neighbour after the router dies needs `BATADV_OGM_MAX_ORIGDIFF` (5) newer seqnos → failover up to 5 × orig_interval; the stored router throughput is stale | batman-adv source, `batadv_v_ogm_route_update()` (§6) | Local fast-repair patch, Part A only (ADR-038, §6); 1 s timers |
| The overhead model missed 802.11s **beacons**, **ELP unicast probes** (2 × 200 B per idle neighbour per ELP interval; cannot be disabled in stock batman), peering frames and the **3× wireless rebroadcast** of flooded frames | batman-adv source; OpenMANET analysis | New model §12; T11 measures all of them |
| batman **re-derives skb priority from the DSCP precedence at every relay hop** | batman-adv source | QoS by DSCP precedence classes, CS6 for voice (ADR-041, §10); explicit skb->priority (ADR-023) dropped |
| batman **multicast packet type** is limited to 1280 B: the inner frame with a 12-B header and 6 B per destination; MPEG-TS datagrams of 7 × 188 B never fit | batman-adv source | Video datagrams carry 4 × 188 B (752 B payload): they fit the multicast packet type up to 79 subscriber nodes (§8) |
| OpenMANET gave up listener-aware multicast (ATAK SA asymmetric/disappearing) and floods; **voice loses 5–10 % at 3 nodes** because broadcast frames are unacknowledged and sent at the lowest rate | OpenMANET analysis | Listener-aware only, no deliberate flooding; nodes subscribe ATAK groups themselves; static bridge mdb entries on `usb0`; ACKed 802.11 unicast on every hop (ADR-042, ADR-171, §8) |
| **EU HaLow mesh is practically unusable**: 2.8 % duty cycle applies to mesh points; OpenMANET EU build: 4/20 pings, 11–32 s; Morse: "we do not support mesh in EU". Morse driver built against OpenWrt backports, USB −110 enumeration bugs on 2.2.3, relay MMRC wedge > 4 Mb/s, MPDU ≈ 1584 B → MTU problems, metric bias vs mt76 | OpenMANET + Morse statements | HaLow removed from the project (ADR-037, ADR-054) |
| **MTU problems** in OpenMANET (Morse MPDU ≈ 1584 B) | OpenMANET analysis | MTU discipline: 1560 on mesh interfaces, 1500 on `bat0`, fallback 1460 + MSS clamp + DHCP option 26; MSS clamp on gateway WAN always (§4.3, T25) |
| EU 5 GHz: 5470–5725 MHz serves all portable ground nodes as DFS masters; the decision text requires a uniform channel-selection probability and forbids UAS use; separate channels per mounting only came from maximising power per class | EU 2022/179 as amended by 2022/2307, Annex Tables 1–3 | One DFS `mesh5` for all ground nodes on a per-mesh hashed channel pair; `uas` nodes `mesh24` only (ADR-055, §15) |
| Italian amateur 5 GHz allocations are fragmented (no 40 MHz channel) | PNRF | `ham-it` dropped |

### 2.2 Adopted from OpenMANET

| Idea | Where in Skein |
|---|---|
| Beacon interval, peering and `mcast_rate` tuning; per-band RSSI threshold; fixed channels | §4 |
| Plink timeouts 255 (avoids the 300 s SAE peer block) | §4, §13 |
| MTU discipline + MSS clamp | §4.3, §7, §11 |
| DSCP precedence that survives every hop | §10 |
| Always-open capture + TX gate; FEC loss adaptation | `03-architecture.md` §6.1 |
| Camera CoT format (`b-m-p-s-p-loc` + `__video`); videorate-style control loop (later, with the adaptive encoder, §18) | `03-architecture.md` §6.2 |
| Radio marker suppression while an EUD is attached; `external_cot` + NMEA on UDP 4349 | `03-architecture.md` §6.3 |
| batman-driven gateway selection | §11 |
| Image naming board-chip-bus; release SHA256SUMS + BUILD_INFO + bench results; per-release decision-vector tests | `07-software.md` |

**Not adopted:** OpenWrt; single-slot sysupgrade; alfred (§14); flooding multicast; gossip-negotiated IPAM with
reboots; a single multicast group for all talkgroups; browser PTT.

## 3. Design principles

1. **One flat L2 mesh** across both bands: `bat0` over `mesh24` + `mesh5` (ATAK multicast and per-node DHCP depend on it).
   It is one IP link (RFC 4903's multi-access link model) with one on-link prefix (ADR-137).
2. **Reuse first, tuned** (ADR-048): batman-adv V, 802.11s, wpa_supplicant, systemd-networkd, dnsmasq, nftables, tc.
   Local kernel patches are few, each with an ADR: batman fast repair (ADR-038), and three in Skein's cfg80211: DFS
   state per network namespace (ADR-109), the mesh IGTKs that Linux refuses since 7.3, carried until a stable kernel has
   the fix (ADR-131), and a released netlink socket acted on only in its own namespace (ADR-160). The simulator's
   mac80211_hwsim has its own (ADR-088). Custom code is thin glue.
3. **2.4 GHz is the common band.** Every node, including `uas` nodes, is on `mesh24`; it is batman's primary
   interface and carries the mesh while `mesh5` waits for its DFS CAC, after a radar event or where `mesh5` is
   off. All ground nodes share one DFS `mesh5` (ADR-055, §15).
4. **Airtime is the scarce resource.** Every periodic frame — beacons, ELP, OGMs, gossip — counts against the
   control-airtime budget per band: ≤ 10 % at typical density, ≤ 20 % in the dense case (REQ-NET-06, §12).
5. **Multicast is listener-aware only** (ADR-042): no deliberate flooding for unreliable listener state. batman's
   multicast packet type carries every packet that fits, one ACKed frame per next hop, and Skein's own packets are
   sized to fit it (ADR-171). Larger packets go as unicast copies to ≤ 16 subscriber nodes; batman floods only those
   (EUD-originated) that meet more (§8).
6. **Priorities are DSCP classes**, set at the source and enforced at the EUD ingress (ADR-041).
7. **Fast repair in the kernel, judgement in userspace:** the patch reacts to dead neighbours; `skein-linkd` decides
   which neighbours are dead or gray and never partitions the mesh.
8. **Gateways are optional and plural**; the mesh never depends on internet access (ADR-043).
9. **Everything measurable:** every knob has a metric and a test (T3, T11–T13, T15, T22–T25).

## 4. Underlay: 802.11s on `mesh24` + `mesh5`

Both bands of the Wi-Fi card (provisional reference AW7916 / MT7916, mt76 `mt7915e`; final choice at WPR.1,
ADR-061) run a mesh point interface with HWMP forwarding disabled; batman-adv sees each as a hard interface. Peering
and SAE run in wpa_supplicant (`user_mpm=1`); `skein-radiod` generates the configs. Driver findings below
(`mt7915e`) apply to the AW7916; `skein-radiod`/`skein-linkd` use nl80211/cfg80211 only and keep driver specifics in
quirk modules (§13, ADR-063).

### 4.1 Link settings (ADR-040)

| Setting | `mesh24` | `mesh5` | Note |
|---|---|---|---|
| Channel (etsi) | 1+5 HE40 (2402–2442 MHz), fixed; HE40 forced (patch 301, no 20/40 coexistence fallback; V-NET-14) | one DFS HE40 pair per mesh, hashed from the mesh ID (§4.4, §15) | never auto channel |
| Max EIRP (etsi) | 20 dBm | 27 dBm (500 mW, no TPC) | TX power formula §4.2 |
| Mounting | every node (`ground`, `uas`) | `ground` only; off on `uas`; down while mounting is unset | §15 |
| DFS | — | every node is a DFS master; CAC 60 s at boot | §4.4 |
| HWMP forwarding | `mesh_fwding=0` | same | batman routes |
| Path learning | `mesh_nolearn 1`, set by radiod over nl80211 after the join, an action of its plan (ADR-210) | same | upstream since Linux 5.9; wpa_supplicant does not set it (ADR-063) |
| Security | SAE, CCMP-128, PMF required (`ieee80211w=2`), shared passphrase | same | always on in v1 |
| Basic rates | 6/12/24 Mb/s (802.11b rates disabled) | 6/12/24 Mb/s | |
| Beacon interval | 200 TU | 200 TU | |
| Multicast/broadcast rate | 24 Mb/s | 24 Mb/s | applies to OGMs, ELP broadcasts, floods |
| Peering RSSI threshold | −80 dBm | −82 dBm | |
| `max_peer_links` | 16 | 16 | |
| Plink retry/confirm/holding timeouts | 255 | 255 | avoids the 300 s SAE peer block |
| `mesh_max_inactivity` | 30 s | 30 s | |
| MTU | 1560 | 1560 | §4.3, V-NET-3 |
| Distance (ACK/CCA timeout) | 5000 m | 3000 m | supported on mt7915e, but the coverage class applies to both bands of the card: one value per node = max of the two (5000 m) (§4.2, ADR-063) |
| Queueing | fq_codel + AQL + airtime fairness (mac80211 defaults) | same | active by default on mt7915e (ADR-063) |
| TX beamforming | off | off | ADR-037, ADR-063 (mechanism on mt76: verify) |
| HE ER-SU (extended range) | not used in v1 | same | ADR-063: later research (§16, §18) |
| Chains / spatial streams | 2T2R (ports 1–2) | 2T3R, 2 SS: TX on ports 1–2, port 3 RX only (DFS RX and MRC) | AW7916 port map (ADR-067); mesh uses a normal CAC, no background/zero-wait DFS |
| 6 GHz | not used (shares the 5 GHz radio; VLP rules unsuitable) | | |

**What PMF protects** (`ieee80211w=2`, REQ-NET-08):
- **Robust management frames to one peer:** the pairwise key (CCMP-128).
- **Group-addressed ones,** such as the channel switch announcement of a radar move (§4.4): BIP-CMAC-128 with the
  sender's IGTK, which each peer gets in the mesh peering. cfg80211 refuses a mesh point's IGTKs (key index 4) since
  Linux 7.3, 7.4 included, so peers dropped these frames. Skein's cfg80211 carries the fix until a stable kernel has
  it (ADR-131).
- **Not beacons:** neither wpa_supplicant's mesh nor mac80211 protects mesh beacons (no BIGTK), so a forged beacon is a
  separate risk (#391).

Example configs (generated by `skein-radiod` for Skein's wpa_supplicant, 2.12.2 + the patches of §4.2; the VM test
`wpa-supplicant` runs these settings on hwsim, ADR-084; until S3.04 the sim nodes' static mesh writes them from the
same plans, ADR-100). wpa_supplicant does not set `mesh_nolearn`: radiod sets it to 1 over nl80211 after the join
(with `mesh_fwding=0`; ADR-210). radiod writes the files in `/run/skein/radiod`, which its restarts keep (ADR-209).

```
# /run/skein/radiod/wpa_supplicant-mesh24.conf  (etsi, every node incl. uas)
ctrl_interface=/run/wpa_supplicant # both bands' units share it; systemd keeps it when one stops (ADR-209)
country=IT                         # the profile's regdomain (05 §2)
user_mpm=1
max_peer_links=16
mesh_max_inactivity=30
network={
    ssid=<hex of "skein-<meshname>">   # mesh ID, hex-encoded by skein-radiod (any UTF-8 name is safe, ADR-076)
    mode=5                         # mesh point
    frequency=2412                 # ch 1 primary, ch 5 secondary → 2402–2442 MHz
    scan_freq=2412                 # the scan before the join covers this frequency only, not 2.4/5/6 GHz (ADR-209)
    fixed_freq=1                   # patch 464: keep the primary channel (no OBSS swap), the same on every node
    ht40=1
    he=1
    max_oper_chwidth=0             # 20/40 MHz only
    noscan=1                       # patch 301 (mesh noscan): HE40 forced, no 20/40 coexistence fallback (V-NET-14)
    beacon_int=200
    mesh_basic_rates=60 120 240    # 6/12/24 Mb/s (units of 100 kb/s); no 802.11b rates
    mcast_rate=24                  # Mb/s; patches 460/463, set at mesh join
    mesh_fwding=0
    mesh_rssi_threshold=-80
    dot11MeshRetryTimeout=255
    dot11MeshConfirmTimeout=255
    dot11MeshHoldingTimeout=255
    key_mgmt=SAE
    sae_password=<hex of /persist/skein/mesh-passphrase>   # hex: any printable passphrase, no quoting (ADR-100)
    pairwise=CCMP
    group=CCMP
    ieee80211w=2
    id_str="<32 lowercase hex>"    # 16 bytes from getrandom, new for each file written (ADR-191 item 2, ADR-209)
}
```

```
# /run/skein/radiod/wpa_supplicant-mesh5.conf  (etsi, mounting = ground; not generated for uas or unset)
ctrl_interface=/run/wpa_supplicant
country=IT                         # required: patch 010 allows DFS channels only when a country is set
user_mpm=1
max_peer_links=16
mesh_max_inactivity=30
network={
    ssid=<hex of "skein-<meshname>">
    mode=5
    frequency=<order[0]>           # primary of the hashed pair (§4.4): 5500 (100+104), 5540 (108+112) or
                                   # 5660 (132+136); DFS, CAC 60 s before mesh5 transmits
    scan_freq=<order[0]>           # as on mesh24: the frequency above only (ADR-209)
    fixed_freq=1                   # patch 464, as on mesh24
    ht40=1
    he=1
    max_oper_chwidth=0             # 20/40 MHz only (no VHT80/HE80)
    beacon_int=200
    mesh_basic_rates=60 120 240
    mcast_rate=24
    mesh_fwding=0
    mesh_rssi_threshold=-82
    dot11MeshRetryTimeout=255
    dot11MeshConfirmTimeout=255
    dot11MeshHoldingTimeout=255
    key_mgmt=SAE
    sae_password=<hex of /persist/skein/mesh-passphrase>   # hex: any printable passphrase, no quoting (ADR-100)
    pairwise=CCMP
    group=CCMP
    ieee80211w=2
    id_str="<32 lowercase hex>"    # as on mesh24
}
# Mesh DFS needs patches 010/011/012 (§4.2) on every node (V-NET-9).
```

### 4.2 Radio-level settings applied by `skein-radiod`

- Regdomain IT with the stock upstream `wireless-regdb` (ADR-060, `05-regulatory-profiles.md`). `mesh5` starts only with
  `mounting = ground`; while mounting is unset, `mesh24` runs, `mesh5` stays down and the dashboard shows a banner.
- TX power per band: `tx_total_dBm = min(requested, card_max, max_EIRP − antenna_gain_dBi + feed_loss_dB)`. EIRP
  limits apply to the total of all chains; the configured value is the TOTAL across chains (confirmed: mt76
  subtracts the path delta; ADR-063). Profiles with a conducted limit (`fcc`) add `maxConductedDbm` to the min
  (`05-regulatory-profiles.md`). Defaults: `antenna_gain_dbi` 5 dBi (bundled antennas, verify), `feed_loss_db` 0
  (capped at 3 dB). Example with the defaults and no request: `mesh24` min(card_max, 20 − 5 + 0) = 15 dBm total over
  2T2R (≈ 12 dBm per chain); `mesh5` min(card_max, 27 − 5 + 0) = 22 dBm total (≈ 19 dBm per chain on 2 TX chains).
- A failed regulatory validation takes down only the affected band. No per-node channel or width override in v1.
- Distance: one value per node, the max of the two band settings (5000 m with the defaults of §4.1), set over nl80211
  as the coverage class `iw phy <phy> set distance` computes: `(d + 449) / 450` with `d` in metres, rounded up, at
  most 255 (iw 6.17 `phy.c:678-687`, IEEE 802.11-2007 table 7-27), so 12 for 5000 m; a profile distance above
  114 750 m fails the build (05 §4 A18). radiod plans it before the first start when the value read differs, and not
  on a card whose quirk module has no coverage class or reads it unverified, such as hwsim and mt7996e (ADR-210,
  ADR-211). On mt7915e the coverage class applies to both bands of the card (max of the two) and changes only ACK/CCA
  timeouts (ADR-063).
- Deterministic MACs (§9), MTU 1560, `mesh_nolearn 1` over nl80211 after the join (ADR-210), beamforming off on mesh.
- wpa_supplicant 2.12.2 (pinned by Skein) + one upstream backport and OpenWrt hostapd patches, on every node
  (ADR-063, ADR-084; sources, hashes and rebase notes in `nix/pkgs/wpa-supplicant/patches.nix`):

  | Patch | Purpose |
  |---|---|
  | hostap `1e07a2ade` | mesh: HE40 on 2.4 GHz at all (2.12.x limits a 2.4 GHz mesh to 20 MHz) |
  | 010 | mesh: allow DFS channels (only when the config sets `country`) |
  | 011 | mesh: deterministic channel on channel switch |
  | 012 | nl80211: set HANDLE_DFS for mesh channel switch |
  | 013 | nl80211: fail a channel-switch request that does not fit |
  | 212 | `WLAN_SUPP_RATES_MAX` in `defs.h` (needed by 460) |
  | 300 | `noscan` fields of the AP code (used by 301) |
  | 301 | mesh noscan: forces HE40 on `mesh24` (owner decision: no 20/40 coexistence fallback; V-NET-14) |
  | 460, 463 | `mcast_rate` network field, set at mesh join |
  | 464 | fix mesh OBSS check (with `fixed_freq=1`) |

  Without 010/011/012 a radar hit can split the mesh (V-NET-9: verify on WPR).

### 4.3 MTU and MSS (design note, ADR-053)

- `mesh24`/`mesh5` MTU 1560 so that `bat0` carries 1500-byte frames (inner Ethernet header + batman unicast header +
  VLAN headroom) without fragmentation — verify on mt76 (V-NET-3).
- Fallback if 1560 is not possible: `bat0`/`br0` MTU 1460 + MSS clamping on every node + DHCP option 26 (MTU) to EUDs.
- MSS clamping on the gateway WAN regardless of the above (§11).
- batman `fragmentation 1` stays enabled as a safety net only. T25 checks TCP + TLS at 1500 across hops.

### 4.4 `mesh5` channel selection and DFS (ADR-055)

`skein-radiod` derives one channel order per mesh from the mesh ID, so every node of a mesh picks the same pair and
different meshes spread uniformly over the allowed pairs (EU uniform-probability rule, §15):

```
pairs = [100+104 (5490–5530 MHz), 108+112 (5530–5570 MHz), 132+136 (5650–5690 MHz)]
order = chan-seq-v1(mesh ID, pairs)                      # 05 §3.4, ADR-078; uniform over all 3! = 6 orders → each pair is
                                                         # order[0] with p = 1/3; same hash on every node
boot (mounting = ground):  CAC 60 s on order[0] → mesh5 transmits (mesh24 already carries the mesh)
in service:                radar monitoring on the operating pair
radar on order[i]:         vacate within 10 s; order[i] enters 30-min non-occupancy;
                           move to the next available pair in order (CAC 60 s there);
                           mesh channel switch via patches 011/012 (V-NET-9)
no pair available:         mesh5 down, mesh24 keeps the mesh, dashboard alarm
non-occupancy of order[0] ends: return to order[0]
mounting = uas:            mesh5 off (no wpa_supplicant@mesh5)
mounting unset:            mesh5 down, dashboard banner; mesh24 runs
```

- Weather-radar pairs 116+120 and 124+128 (5600–5650 MHz, 10-min CAC) are not used (assumption A-REG-3, ADR-068);
  140+144 exceeds 5725 MHz.
- wpa_supplicant mesh does a normal CAC; there is no background/zero-wait DFS for mesh.
- All nodes of a mesh move together because they follow the same order (T24, AT-v1 step 13).
- Max 27 dBm EIRP (500 mW: 1 W limit − 3 dB, because Linux/mt76 has no TPC).

## 5. batman-adv configuration

`bat0` is created by systemd-networkd (`[BatmanAdvanced]` netdev); remaining and per-hard-interface options are
applied by `skein-radiod` over batman's generic netlink. The `.network` files of `bat0`, `br0` and the hard interfaces
set `LinkLocalAddressing=no` and hold no static IPv6, or networkd turns IPv6 back on (§7, ADR-180). Values are fixed
by ADR-038/ADR-040 (no per-profile timers); the timer levers in §6.5 and §12 change them only on T3/T11 evidence.

| Option | Value | Why |
|---|---|---|
| Version | pinned batman-adv release (latest at bootstrap, chosen in WP0.2) + fast-repair patch (§6); out-of-tree module kept building against the latest stable kernel (ADR-062, risk N17) | identical module in sim and hardware (R22) |
| routing_algo | `BATMAN_V` | throughput metric, ELP |
| Primary hard interface | **`mesh24`** (added to `bat0` before `mesh5`; batman makes the first active hard interface primary) | the band every node has, up during CAC and on `uas` nodes; originator address = `02:73:00:NN:00:24` |
| orig_interval | 1000 ms | repair speed; cost in §12 |
| elp_interval | 1000 ms on `mesh24` and `mesh5` | dead detection (§6) |
| aggregated_ogms | 1 | fewer frames |
| multicast_mode | 1 | listener-aware multicast (§8) |
| multicast_fanout | 16 | unicast copies up to 16 subscriber nodes, for packets too large for the multicast packet type (§8) |
| distributed_arp_table | 1 | ARP answered from the DHT instead of flooding |
| bridge_loop_avoidance | 1 | safety if a wired LAN is ever bridged on two nodes |
| bonding | 0 | bands too asymmetric for packet striping |
| fragmentation | 1 | fallback only; MTU sized to avoid it (§4.3) |
| hop_penalty | default (15) | |
| gw_mode | `server` on gateways (with configured uplink bandwidth), `client` elsewhere | §11 |
| fast_repair (module parameter) | 1 | §6 |
| throughput_override | unset | mt76 reports expected throughput |

If `mesh24` goes down, batman promotes `mesh5` to primary and the originator address becomes `02:73:00:NN:00:05`;
the gateway MAC → node ID mapping decodes N from either MAC, since both encode it (verify the route churn this
causes).

Requirements for the batman multicast packet type (`batadv_mcast_forw_mode_by_count`; else unicast copies or
flooding, ADR-171): every originator announces the capability, every active hard interface of every node has an MTU
≥ 1280 B (`IPV6_MIN_MTU`), and the frame with its destination list fits 1280 B (§8). All Skein nodes run the same
release with hard interfaces of 1560 B (§4.3), so only the size limit matters. A node with a hard interface below
1280 B, or whose OGMs carry no multicast announcement, turns the packet type off for every sender while it is in the
mesh and for up to 400 s after it leaves, until its originator entry is purged (2 × `BATADV_PURGE_TIMEOUT`).
`skein-radiod` refuses such an interface (S3.07, ADR-171).

Known stock behaviours to live with: flooded broadcasts are sent **3×** on wireless interfaces (hard-coded); the
B.A.T.M.A.N. V half-duplex penalty is a flat ½ on same-interface forwarding; ELP probes cannot be disabled.

## 6. Fast-repair patch (ADR-038)

### 6.1 Problem

```c
/* net/batman-adv/bat_v_ogm.c, batadv_v_ogm_route_update() — stock, abridged (check against the pinned release) */
if (router == neigh_node)
        goto out;                                        /* OGM came via the current router */
if (router) {
        seq_diff          = neigh_last_seqno - router_last_seqno;
        router_throughput = router_ifinfo->bat_v.throughput;  /* stored at the last OGM via the router */
        neigh_throughput  = neigh_ifinfo->bat_v.throughput;
        if (seq_diff < BATADV_OGM_MAX_ORIGDIFF &&             /* 5, main.h */
            router_throughput >= neigh_throughput)
                goto out;                                /* keep the current router */
}
batadv_update_route(bat_priv, orig_node, if_outgoing, neigh_node);
```

- Route changes happen only here, i.e. only when an OGM arrives.
- **Dead router:** no more OGMs arrive via it, but its stored throughput stays at the last (good) value. A worse
  alternative wins only once its OGM is `BATADV_OGM_MAX_ORIGDIFF` (5) seqnos newer → up to 5 × orig_interval of
  black-holed traffic (5 s at 1 s timers).
- **Degraded router:** the stored path throughput does not reflect the current first-hop link quality, so a
  better alternative is ignored until the router's next OGM refreshes it.
- **Rebooted originator** (#367): the 5 × orig_interval bound does not hold.
  - A node's OGM seqno starts at a random value at every boot (`batadv_v_ogm_init`). Its first OGM after the reboot
    is accepted as a restart (`batadv_window_protected`), over the band that carries it first.
  - `seq_diff` is a signed 32-bit difference, so in about half the reboots the new seqno looks older than the stale
    router's: `seq_diff < 5` holds, and the router stays while its stored throughput is ≥ the new path's.
  - It stays until its band carries the node's OGMs again (`mesh5` only after the node's CAC, ADR-109; never while
    this node keeps a stale peering with it, §13), or until batman purges it, `BATADV_PURGE_TIMEOUT` (200 s,
    `main.h`) after its last OGM or ELP over that band (`batadv_purge_orig_neighbors`). Traffic to the node is
    black-holed meanwhile.
  - In the other half the new seqno is ≥ 5 newer, and the first OGM over the other band wins at once. So ADR-109's
    "the node's restarted numbers are older" holds in about half the reboots.
  - No stock setting shortens it: the timeout is compile-time, and taking the band's interface down or out of `bat0`
    drops every neighbour on it.

### 6.2 Design (Part A only)

**Current first-hop throughput in route comparison.** When comparing, use
`router_throughput = min(stored OGM path throughput, current link throughput of the router neighbour)`, where the
current link throughput is batman's ELP throughput of that neighbour, **forced to 0 immediately when the neighbour
is dead** — not the slow EWMA, which would take many ELP intervals to fall. A flag set by the ELP worker carries
"dead" into OGM processing:

```c
/* sketch; names to be checked against the pinned release */
/* ELP worker (bat_v_elp.c), per hard-interface neighbour, every elp_interval: */
hardif_neigh->bat_v.dead = station_gone                       /* cfg80211 station query returned -ENOENT */
                        || time_after(jiffies, hardif_neigh->last_seen + 3 * elp_interval); /* no ELP */

/* batadv_v_ogm_route_update() (bat_v_ogm.c), comparison only: */
link = router_hardif_neigh->bat_v.dead ? 0 : ewma_throughput_read(&router_hardif_neigh->bat_v.throughput);
router_throughput = min(router_ifinfo->bat_v.throughput, link);
```

Effect:
- **Dead router:** its comparison value is 0 from the ELP run that sees the death; the next OGM from any alternative
  wins in the stock code path (`seq_diff < 5` and `0 < neigh_throughput`). Reroute time ≈ detection + ≤ 1
  elp_interval + ≤ 1 orig_interval.
- **Degraded router:** the EWMA lowers the comparison value; the next OGM from a better neighbour wins.
- Part A affects only the local comparison; OGM forwarding and the OGM format are unchanged.

**Dead-state sources:**

| Source | Typical cause | Visible to batman |
|---|---|---|
| cfg80211 station gone (`-ENOENT`) | `skein-linkd` peer removal (§13: ≥ 8 consecutive TX failures, inactive > 3 × ELP interval, or gray-zone BLOCK); mac80211 inactivity (30 s); peering loss | at the next ELP run (≤ 1 elp_interval) |
| no ELP received for 3 × elp_interval | neighbour vanished silently | after 3 s |

**A rebooted neighbour** (§6.1, #367) is caught by the second source.
- **Station gone** fires only if this node dropped the old instance's station (its CLOSE, or 30 s of silence while
  the node was off). If it keeps a stale peering (§13), the station looks alive and this source never fires.
- **No ELP** fires either way: no ELP from the node arrives over that band until the two peer again. Without a station
  this node drops its data frames (mac80211 `ieee80211_rx_mesh_check`), and a stale peering holds the old instance's
  group key, not the new one's (random at every start, wpa_supplicant `__mesh_rsn_auth_init`).
- So with Part A the reroute after a reboot takes as long as for a silent neighbour, whatever the new seqno.

**No Part B.** An earlier design also re-selected the router immediately on neighbour death, among neighbours whose
last OGM seqno was within `BATADV_OGM_MAX_ORIGDIFF` of the newest. Dropped: echoed OGMs from downstream neighbours
(which route via this node and re-broadcast its forwarded OGM with the same seqno) look like fresh alternatives and
create transient loops, and B.A.T.M.A.N. V OGMs carry no previous-hop field to filter them.

### 6.3 Safety argument

- Part A can only lower the current router's comparison value; it never makes stale information look better. A
  switch still requires an OGM received via the candidate, with the stock seqno rules.
- Residual echo window: batman forwards an OGM only if it came via its router, so downstream echoes follow this
  node's own forwards shortly; after the router died this node forwards nothing until it has switched. An echo can
  win only if it is processed after the router's comparison value dropped and before an OGM via a real alternative.
  The simulator's loop check counts only loops that two once-a-second snapshots show (ADR-205), so S5.04's
  data-plane loop counters (#73) settle which check covers this window.
- Transient loops during convergence remain possible as in stock batman and are bounded by the TTL.
- `fast_repair=0` restores stock behaviour (A/B comparison in T3/T12, field fallback).

### 6.4 Packaging

- Patch in `nix/pkgs/batman-adv/patches/`, applied to the pinned batman-adv release; GPL-2.0-only (ADR-001); not
  upstreamed; rebased with every batman upgrade and checked at every kernel bump (ADR-062; risks N5, N17, R22).
- Module parameter `fast_repair` (0/1); Skein sets 1 via modprobe options. The simulator loads the same module
  (ADR-049).
- Not one of the patented mechanisms (§1), so the patents do not block WP2.10.

### 6.5 Definition of done (WP2.10, replaces gate G2)

- REQ-NET-07 (priority M): dead-link reroute **p95 ≤ 1.5 s** on dual-band paths with `fast_repair=1` (T3/T12: sim,
  then WPR on air, then AT-v1 step 10); degraded links switch at the next OGM from a better neighbour; node crash
  measured as well.
- **No forwarding loops** in the `node-churn`, `marginal-link`, `gray-zone` and `degraded-not-dead` scenarios (08 §2.5,
  ADR-187); in the simulator's routing tables, none that two once-a-second snapshots in a row show, the transient
  loops of §6.3 tolerated (ADR-205).
- Baseline with `fast_repair=0` recorded in runs of its own, one per setting (08 §2.1), compared with
  `skein-sim compare` (ADR-173).
- Levers if p95 > 1.5 s in T3, in this order: lower `elp_interval` on `mesh5`; then `orig_interval` 500 ms. Each
  needs a T11 re-check (§12); note that the §12 overhead lever (adaptive ELP 2–3 s) pulls the other way.

## 7. Bridge, DHCP, filtering

```
br0 = bat0 + usb0      (eth0 is never bridged: dev port, or WAN on gateways)
br0   MAC 02:73:00:NN:00:01, 10.73.N.1/16 + anycast service IP 10.73.255.254 (ADR-065), MTU 1500,
      multicast snooping on, IGMP querier on (one active per mesh by election); no IPv6, so no MLD queries (ADR-180)
usb0  MAC 02:73:00:NN:00:0E (device side); host side (EUD) = EUI-48 from the 24AA02E48 EEPROM (§9);
      permanent mdb entries for SA, GeoChat, primary + secondary TG (§8); not a permanent multicast router port
dnsmasq on br0: DHCP 10.73.N.100–199, lease 12 h; DNS server on 10.73.N.1 (hosts skein-*.mesh from gossip)
      option 1 (subnet mask) 255.255.0.0: the whole mesh is on-link for the EUD (RFC 1122 §3.3.1.1, ADR-137)
      options 3 (router) and 6 (DNS): not sent (default, ADR-065)
      option 3 = 10.73.N.1 only, when the EUD default-route toggle is on (§11)
      option 26 (MTU 1460) only in the MTU fallback (§4.3)
      DHCPv4 only: no IPv6 dhcp-range, no router advertisements (enable-ra), never option 108 (RFC 8925, ADR-180)
sysctl: net.ipv4.ip_forward=1, net.ipv4.conf.*.send_redirects=0, net.ipv6.conf.all.forwarding=0 (default)
      net.ipv6.conf.<if>.disable_ipv6=1 on mesh24, mesh5, bat0, br0 and usb0: written by whatever first brings
      the interface up, before link-up and after any move to another namespace (ADR-180)
```

On x86-bench nodes the EUD Ethernet port takes the place of `usb0` in all rules below.

**Anycast service IP** (ADR-065): `10.73.255.254` is configured on `br0` of every node and serves only the local
EUD (RTSP `:8554`, CoT TCP `:8087`, NTP `:123`, dashboard `:80`, Mumble `:64738`; §9). The bridge filter drops ARP
and IP for it on `bat0` in every direction, so it never crosses the mesh and the same address is valid on every
node.

nftables, generated by `skein-radiod` (illustrative; final rules validated in WP2). This ruleset and the gateway table of
§11 load with nft 1.1 as written, with N set; chains are not named `fwd`, an nft keyword (#160):

```
table bridge skein {
  chain pre {
    type filter hook prerouting priority -200; policy accept;
    # EUD ingress DSCP rewrite (ADR-041): phones cannot self-promote; voice and SA get their class
    iifname "usb0" ip daddr 239.73.16.0/24 ip dscp set cs6 accept              # PTT talkgroups (Vx)
    iifname "usb0" ip daddr { 239.2.3.1, 224.10.10.1 } ip dscp set af41 accept # ATAK SA, GeoChat
    iifname "usb0" ip dscp != cs0 ip dscp set cs0                              # everything else
  }
  chain anycast {
    # anycast service IP (ADR-065): node-local; ARP and IP for it never cross the mesh
    arp saddr ip 10.73.255.254 drop
    arp daddr ip 10.73.255.254 drop
    ip saddr 10.73.255.254 drop
    ip daddr 10.73.255.254 drop
  }
  chain forward {
    type filter hook forward priority 0; policy accept;
    # only IPv4 and ARP cross the mesh (ADR-180): no IPv6, no other EtherType, no VLAN-tagged frame
    iifname "bat0" ether type != { ip, arp } drop
    oifname "bat0" ether type != { ip, arp } drop
    iifname "bat0" jump anycast
    oifname "bat0" jump anycast
    # DHCP never crosses the mesh (each node serves its own EUD; also stops batman gw-client DHCP interception)
    oifname "bat0" udp dport { 67, 68 } drop
    iifname "bat0" udp dport { 67, 68 } drop
    # chatty LAN protocols from EUDs stay local
    iifname "usb0" oifname "bat0" udp dport { 137, 138, 1900, 5355 } drop
    iifname "usb0" oifname "bat0" udp dport 5353 limit rate over 10/second drop
  }
  chain in {
    type filter hook input priority 0; policy accept;
    iifname "bat0" ether type != { ip, arp } drop
    iifname "bat0" jump anycast
    iifname "bat0" udp dport 67 drop
  }
  chain out {
    type filter hook output priority 0; policy accept;
    oifname "bat0" ether type != { ip, arp } drop
    oifname "bat0" jump anycast
    oifname "bat0" udp dport 68 drop
  }
}

table inet skein {
  chain forward {
    type filter hook forward priority 0; policy accept;
    # EUD default route on: EUD internet traffic routed by this node to the selected gateway → bulk
    iifname "br0" oifname "br0" ip saddr 10.73.N.100-10.73.N.199 ip daddr != 10.73.0.0/16 ip dscp set cs1
    # containers (bridged podman/netavark network by default, ADR-069) → bulk
    ip saddr 10.88.0.0/16 ip dscp set cs1   # podman/netavark default subnet, NATed behind the node (ADR-070 D8)
  }
  # local bulk daemons → CS1 by cgroup or uid
}
```

Rate caps (tc on `bat0` egress, i.e. per node; burst values tuned in T13):

```
tc qdisc add dev bat0 clsact
tc filter add dev bat0 egress protocol ip flower ip_tos 0x60/0xfc action police rate 5mbit burst <b> drop   # CS3 video
tc filter add dev bat0 egress protocol ip flower ip_tos 0x20/0xfc action police rate 2mbit burst <b> drop   # CS1 bulk
```

Gateway rules: §11.

## 8. Multicast (ADR-042: listener-aware only, no flood fallback)

Mechanisms:
- batman `multicast_mode=1`; bridge `br0` multicast snooping on; IGMP querier enabled on every node (one active per
  mesh by election); no MLD queries, as no IPv6 crosses `bat0` (ADR-180).
- **EUD side: static mdb entries, not a router port.** `usb0` is *not* a permanent multicast router port: batman
  would then request all routable multicast at every node with an EUD, pulling every video stream to every node.
  Instead `skein-radiod` installs permanent bridge mdb entries on `usb0` for ATAK SA, GeoChat and the node's primary
  + secondary talkgroup, and updates them when the TG selection changes:

  ```
  bridge mdb add dev br0 port usb0 grp 239.2.3.1 permanent        # ATAK SA
  bridge mdb add dev br0 port usb0 grp 224.10.10.1 permanent      # GeoChat
  bridge mdb add dev br0 port usb0 grp 239.73.16.<p> permanent    # primary TG
  bridge mdb add dev br0 port usb0 grp 239.73.16.<s> permanent    # secondary TG
  ```

  These groups reach the EUD independent of its IGMP behaviour (unchanged by ADR-065). Other talkgroups follow the
  EUD's own IGMP via snooping. Video never goes to `usb0` as multicast: the EUD gets it as RTSP from the node.
- Every node's `skein-cotd` joins ATAK SA (239.2.3.1) and GeoChat (224.10.10.1); `skein-pttd` joins its primary +
  secondary TG; `skein-gossipd` joins 239.73.0.1 → these groups reach every node regardless of phone IGMP.
- **Video groups are joined by the viewer node's MediaMTX, not by EUD IGMP** (ADR-064): while its EUD plays
  `rtsp://10.73.255.254:8554/skein-<S>`, the node joins either the HQ or the LQ group of source S (selection in
  `03-architecture.md` §6.2) → video is delivered only to viewer nodes, one rendition each.
- Per packet, batman-adv 2026.4 picks (`batadv_mcast_forw_mode_by_count`, ADR-171): the **multicast packet type**
  whenever the frame with its destination list fits 1280 B and every originator announces it (§5), however few the
  subscriber nodes: one 802.11 unicast frame (ACK/retry, unicast rate) per distinct next hop, carrying the
  destinations behind it; else **unicast copies** to ≤ 16 subscriber nodes (`multicast_fanout`; ACK/retry), one per
  subscriber from the source; else flood (3× per node). Broadcasts, IGMP reports and link-local groups (224.0.0.0/24,
  which every bridged node asks for) are always flooded; no IPv6, non-IP or VLAN-tagged frame enters `bat0` (§7,
  ADR-180).
- **Size** (`batadv_mcast_forw_packet_hdrlen`): the inner Ethernet frame + 12 B + 6 B per destination (+ 2 B for an
  even count) ≤ 1280 B, so UDP over IPv4 carries up to 1238 B less that header: 1220 B to 1 destination, 1128 B to
  16, 932 B to 49.
- Skein-generated CoT and gossip packets stay ≤ 900 B: 900 + 42 + 306 = 1248 B fits 49 destinations.
- Video MPEG-TS uses **4 × 188 B per UDP datagram** (752 B payload): it fits the multicast packet type up to 79
  subscriber nodes, so video is never flooded; cost ≈ 6 % more header overhead than 7 × 188 B.

**"No flood fallback" means:** no deliberate flooding policy (no flooding when listener state is uncertain).
Residual flooding happens only for oversized EUD-originated packets (e.g. CoT > 932 B at 50 nodes, which go as
unicast copies to ≤ 16 subscriber nodes and flood above); accepted and measured in T7.

| Traffic | Group | Subscriber nodes | Size | Expected delivery |
|---|---|---|---|---|
| ATAK SA, GeoChat | 239.2.3.1:6969, 224.10.10.1:17012 | all (cotd joins; static mdb entry to the EUD) | Skein CoT ≤ 900 B; EUD CoT varies | multicast packet type; EUD packets > 932 B at 50 nodes → unicast copies to ≤ 16 subscriber nodes, flood above (every node subscribes, so from 18 nodes) |
| Gossip | 239.73.0.1:7373 | all | ≤ 900 B | multicast packet type |
| PTT TG n | 239.73.16.n | primary/secondary listeners (static mdb entry to the EUD) + EUD Vx on other TGs (IGMP) | ≈ 150 B | multicast packet type (fits with 49 destinations) |
| Video HQ / LQ | 239.73.32.N / 239.73.33.N | viewer nodes (MediaMTX joins HQ or LQ for its EUD's RTSP session) | 752 B payload (4 × 188 B) | multicast packet type (fits up to 79 subscriber nodes) |

Verification: T22 (EUD never sends IGMP: SA, GeoChat and primary/secondary TG voice must still arrive; video arrives
over RTSP from the node); T7 (envelope per traffic class, residual floods); risk N4. **V-NET-11:** verify early in WPR
that the permanent mdb entries on `usb0` deliver these groups to the EUD and that batman's listener announcements pull
video only to nodes whose MediaMTX joined.

## 9. Address and port plan

| Item | Value |
|---|---|
| Mesh subnet | `10.73.0.0/16` |
| IPv6 | none on the mesh or the EUD link: `disable_ipv6` on `mesh24`, `mesh5`, `bat0`, `br0` and `usb0`, only IPv4 and ARP across `bat0` (§7, ADR-180); a dual-stack sketch in §18 |
| Node ID N | 1–254, set at provisioning, no band runs without one (ADR-079); the dashboard suggests `node-id-v1` (hash of the SoC unique ID; x86-bench and sim: `/etc/machine-id`); editable; duplicates detected via gossip + ARP probe |
| Node management address | `10.73.N.1` (on `br0`) |
| EUD DHCP scope (node N) | `10.73.N.100`–`10.73.N.199` (one EUD expected) |
| Anycast service IP | `10.73.255.254` on `br0` of every node; serves only the local EUD; ARP and IP for it are dropped on `bat0`, so it never crosses the mesh (§7, ADR-065) |
| Reserved | `10.73.N.2–99` (static devices, future), `10.73.0.0/24`, `10.73.255.0/24` (contains the anycast service IP) |
| Hostnames | `skein-N`, resolvable as `skein-N.mesh` via every node's dnsmasq (hosts file from gossip) |
| MAC `mesh24` (batman originator, primary) | `02:73:00:NN:00:24` (NN = N in hex) |
| MAC `mesh5` | `02:73:00:NN:00:05` |
| MAC `bat0` / `br0` | `02:73:00:NN:00:01` |
| MAC `usb0` | device side `02:73:00:NN:00:0E` (unchanged); host side (EUD, configfs `host_addr`) = factory-programmed EUI-48 from a Microchip 24AA02E48 I²C EEPROM (breakout on v1 eval kits, on-board on the v2 carrier). It must be globally administered (U/L and I/G bits clear): Linux usbnet names cdc_ether/cdc_ncm links `usb%d` for locally administered MACs, and Android 13/14 EthernetTracker manages only `eth\d` (ADR-065) |
| Gateway mapping | gateway originator MAC (`mesh24`, or `mesh5` if it became primary) → N → `10.73.N.1` |
| ATAK SA | `239.2.3.1:6969` UDP |
| ATAK GeoChat | `224.10.10.1:17012` UDP |
| PTT talkgroup n (1–16) | RTP `239.73.16.n : 40000+2n`, RTCP `+1` (TG1 = 239.73.16.1:40002/40003) |
| Video, source node N | HQ `239.73.32.N:5600`, LQ `239.73.33.N:5600` (UDP MPEG-TS; joined by viewer nodes' MediaMTX, §8) |
| RTSP video to the EUD (MediaMTX) | `rtsp://10.73.255.254:8554/skein-<S>` (S = source node; HQ/LQ chosen by the node, ADR-064) |
| CoT TCP streaming (`skein-cotd`) | `10.73.255.254:8087` TCP, plain (iTAK: configured as TAK server; also available to ATAK) |
| Gossip | `239.73.0.1:7373` UDP |
| Mumble (umurmur) | `10.73.255.254:64738` TCP+UDP for EUD clients |
| Dashboard, `/metrics`, update upload | `http://10.73.255.254/` from the EUD, `http://10.73.N.1/` across the mesh (port 80) |
| SSH | port 22 (keys only) |
| NTP | chrony, port 123: `10.73.255.254` for EUDs; peers mesh-wide |
| NMEA to EUD | UDP 4349 on the Android EUD's IP (ATAK Network GPS); iTAK has no network GPS input |

UDP 5610 (video receiver reports) and 5611 (queue-delay probes) are not used in v1 (ADR-064; §18).

## 10. QoS (ADR-041)

How priorities travel: when batman-adv sends or forwards a frame it sets `skb->priority = 256 + precedence`, where
precedence = DSCP >> 3 of the inner IPv4/IPv6 header (unless the priority is already 256–263). On a relay node the
frame arrives from mac80211 RX, so the priority is **re-derived from the DSCP at every hop**; only the DSCP survives.
mac80211 then maps the 802.1d user priority (UP) to a WMM access category: UP 6–7 → AC_VO, 4–5 → AC_VI,
0 and 3 → AC_BE, 1–2 → AC_BK. Consequence: EF (46) has precedence 5 and would land in AC_VI with SA, so voice uses
**CS6**; video uses **CS3** (AC_BE) so it cannot starve SA.

| Class | DSCP | Precedence = UP | WMM AC | Marked by | Cap |
|---|---|---|---|---|---|
| Voice (PTT RTP/RTCP, Mumble bridge, Vx) | CS6 (48) | 6 | VO | pttd sockets (GStreamer `udpsink` DSCP); nft rewrite for EUD traffic to 239.73.16.0/24 | — |
| SA (CoT, GeoChat, gossip) | AF41 (34) | 4 | VI | daemons (cotd also for CoT republished from CoT TCP clients); nft rewrite for EUD traffic to 239.2.3.1 / 224.10.10.1 | — |
| Video (MPEG-TS) | CS3 (24) | 3 | BE | videod | 5 Mb/s per node (tc police) |
| Default | CS0 | 0 | BE | — (other EUD traffic rewritten to CS0 on `usb0` ingress) | — |
| Bulk (containers, updates, EUD internet via gateway) | CS1 (8) | 1 | BK | nft (container subnet in the forward hook, ADR-069; cgroup/uid for local daemons; gateway forward) | 2 Mb/s per node default |
| batman control (OGM, ELP) | — | `TC_PRIO_CONTROL` (kernel) | verify (T13, V-NET-13) | kernel | — |

Notes:
- `cfg80211_classify8021d()` honours only priorities 256–263 directly; whether batman's `TC_PRIO_CONTROL` frames end
  up in AC_VO or AC_BE must be checked on air in the T13 captures (V-NET-13).
- Control frames also count against the control-airtime budget (≤ 10 % typical / ≤ 20 % dense per band, §12).
- fq_codel + AQL + airtime fairness (mac80211 defaults, active on mt7915e, ADR-063); caps with `tc` policers on
  `bat0` egress (§7).
- Verify the AC on every hop with captures (T13, V-NET-6).

## 11. Gateway (ADR-043)

```
 EUD ─usb0─ node 7 (gw_mode client) ════ mesh ════ node 1 (gw_mode server) ─eth0 (WAN, DHCP client)─ Internet
            default route via 10.73.1.1 on br0              NAT masquerade br0 → eth0, WAN input drop, MSS clamp
            dnsmasq upstream 10.73.1.1                       no forwarding WAN → mesh
```

**Gateway node** (`gateway.uplink_enabled`; Ethernet port = WAN):
- DHCPv4 client on `eth0`, IPv6 off on the WAN (ADR-180); NAT masquerade `br0` → WAN; WAN input policy drop
  (established/related only); no forwarding WAN → mesh; MSS clamp.
- batman `gw_mode server` with the advertised uplink bandwidth: default 10/10 Mbit/s, configurable (set real values).
- Uplink health (`skein-radiod`): carrier + DHCP lease + ping to 2 configurable targets every 5 s; 3 failures →
  withdraw the gateway (`gw_mode client`), 3 successes → restore `gw_mode server`.

```
table inet skein_gw {                                   # gateway nodes only
  chain input {
    type filter hook input priority 0; policy accept;
    iifname "eth0" ct state established,related accept  # (verify DHCP renewals on eth0 pass)
    iifname "eth0" drop                                 # no management from WAN (R15)
  }
  chain forward {
    type filter hook forward priority 0; policy accept;
    tcp flags syn tcp option maxseg size set rt mtu
    iifname "br0" oifname "eth0" accept
    iifname "eth0" oifname "br0" ct state established,related ip dscp set cs1 accept   # return traffic = bulk
    iifname "eth0" drop                                 # no forwarding WAN → mesh
  }
  chain post { type nat hook postrouting priority srcnat; policy accept; oifname "eth0" masquerade; }
}
```

**Other nodes:**
- batman `gw_mode client` (gw_sel_class default). `skein-radiod` reads batman's selected gateway (originator MAC)
  → node ID G → default route via `10.73.G.1` on `br0`. No gossip dependency.
- DNS: local dnsmasq forwards to the gateway's dnsmasq (`10.73.G.1`); chrony may add internet NTP servers while a
  gateway exists.
- batman's gw client mode intercepts EUD DHCP requests; the bridge filter drops DHCP towards `bat0` first (§7), so
  every node keeps serving its own EUD.

**EUD default-route toggle** (per node, default off): off = DHCP without options 3 (router) and 6 (DNS) (§7; the
phone keeps cellular for internet); on = DHCP option 3 = `10.73.N.1` only (ADR-065), the node forwards to the
selected gateway (`send_redirects=0`), EUD internet traffic is marked CS1 and capped (§7, §10).

Several gateways may be active at once; each node follows batman's choice. Failover target ≤ 30 s, default route
and DNS follow (REQ-NET-13, T23, AT-v1 step 11).

## 12. Control-overhead model (2.4 / 5 GHz)

**All numbers in this section are estimates to be replaced by T11 measurements.** Budget (REQ-NET-06) per band:
**≤ 10 %** control airtime at typical density (≤ 8 nodes in mutual range) and **≤ 20 %** in the dense case (20 nodes
in mutual range, 50 nodes total). Timers are 1 s (ADR-038); levers are listed below.

Frame airtime (legacy OFDM broadcast without ACK; HE unicast with ACK):

```
T_bc(L, R) = T_acc + 20 µs + 4 µs · ⌈(22 + 8·L) / (4·R)⌉          L = MPDU bytes, R in Mb/s
T_uc(L, R) = T_acc + T_pre + 8·L / R + T_ack

A_bcn   = T_bc(S_bcn, R_basic) / T_bi
A_ogm   = (1/I_ogm) · Σ_j T_bc(H + P_j, R_mc)        j = 1..⌈N·S_ogm / 512⌉ aggregates, Σ P_j = N·S_ogm
A_elp   = (1/I_elp) · [ T_bc(H + S_elp, R_mc) + 2 · k_idle · T_uc(200 + H, R_uc) ]
A_gsp   = f_gsp · T_uc(S_gsp + H + 12 + 6·d, R_uc)   f_gsp = gossip frames sent per s, d = listed destinations
A_flood = f_flood · 3 · T_bc(S + H, R_mc)            every node rebroadcasts every flooded frame 3×
A_peer  ≈ 0 in steady state (≈ 8 SAE + AMPE frames per new peer link)

Channel load per band  U ≈ Σ over the K nodes in mutual range of (A_bcn + A_ogm + A_elp + A_gsp + A_flood)
```

| Symbol | Meaning | Value used | Source |
|---|---|---|---|
| N, K | originators; nodes in mutual range | 50; 20 (dense) and 8 (typical) | REQ-NET-06 |
| I_ogm, I_elp | OGM and ELP intervals | 1 s | ADR-038 |
| T_bi | beacon interval | 200 TU = 204.8 ms | §4.1 |
| R_mc | multicast/broadcast rate | 24 Mb/s | §4.1 |
| R_basic | beacon rate = lowest basic rate | 6 Mb/s | §4.1 (mt76 beacon rate: verify) |
| R_uc | unicast rate of ELP probes / gossip | 17–100 Mb/s (HE40 MCS0 1 SS ≈ 17 Mb/s) | assumption |
| S_ogm | OGM2 + TVLVs per originator | ≈ 50 B | earlier model |
| H | 802.11 + mesh control + LLC + batman headers | ≈ 60 B | earlier model |
| S_bcn | mesh beacon (HE, RSN, mesh IEs) | ≈ 350 B | assumption |
| k_idle | peers without unicast traffic in the last 100 ms | ≤ 16 (`max_peer_links`) | §4.1 |
| T_acc, T_pre, T_ack | AIFS + mean backoff; HE preamble; SIFS + legacy ACK | ≈ 50 µs; ≈ 50 µs; ≈ 60 µs | assumption |
| gossip | ≈ 2.5 KB/s mesh-wide, ≈ 6.6 frames/s per node, ≈ 580 B incl. destination list | | §14, assumption |

Estimates per band (idle mesh, every peer idle so ELP probes are sent):

| Component | Per node | Channel, K = 20, dense (16 peers each) | Channel, K = 8, typical (7 peers each) |
|---|---|---|---|
| Beacons (350 B @ 6 Mb/s, 4.9/s) | ≈ 0.26 % | ≈ 5.3 % | ≈ 2.1 % |
| OGMs (N = 50 → 5 aggregates @ 24 Mb/s) | ≈ 0.13 % | ≈ 2.6 % | ≈ 1.0 % |
| *(OGMs if R_mc were 6 Mb/s)* | *≈ 0.41 %* | *≈ 8.2 %* | *≈ 3.3 %* |
| ELP broadcast (< 100 B @ 24 Mb/s) | ≈ 0.01 % | ≈ 0.2 % | ≈ 0.1 % |
| ELP probes (2 × 260 B per idle peer per s) | ≈ 0.58–0.90 % (16 peers) | ≈ 12–18 % | ≈ 2.0–3.1 % |
| Gossip (multicast packet type, ACKed) | ≈ 0.14–0.29 % | ≈ 2.8–5.8 % | ≈ 1.1–2.3 % |
| **Total without floods (estimate)** | ≈ 1.1–1.6 % | **≈ 22–32 %** (budget 20 %) | **≈ 6–9 %** (budget 10 %) |
| Each flooded frame per second mesh-wide (260 B) | ≈ 0.05 % | ≈ 1 % | ≈ 0.4 % |

Reading the estimate:
- OGMs at 24 Mb/s are cheap: ≈ 0.13 % per node (the earlier figure of ≈ 0.5 % per node corresponds to 6 Mb/s;
  this model gives ≈ 0.41 % there).
  **ELP probes and beacons dominate** in dense clusters. Probes disappear towards neighbours that carry unicast
  traffic (any unicast within 100 ms), so a busy mesh pays less than an idle one.
- The typical case (K = 8) fits the 10 % budget. The dense case (K = 20) is estimated at 22–32 %, above the 20 %
  budget; T11 must confirm. Documented levers if it does: adaptive ELP interval 2–3 s, `beacon_int` 1000 TU,
  `max_peer_links` 8. A longer ELP interval slows dead-neighbour detection (§6), so T3 is re-run with it. Further
  options (each needs an ADR): higher basic/beacon rate, patching ELP probing (a second kernel change, not planned).
- Floods are the wild card: mDNS is kept across the mesh, rate-limited to 10/s per node (§7); flooded, that could
  cost ≈ 10 % of a K = 20 channel per flooding node. Its airtime is measured in T11 (ADR-069).
- Gossip is sent once per tree edge (≈ N − 1 transmissions per packet); keep it within §14's budget.

## 13. `skein-linkd` — link manager (userspace)

Inputs (sampled 5–10 Hz per band): nl80211 station info (signal/avg, tx/rx bitrate, expected throughput, tx
retries/failed, inactive time), nl80211 survey (channel busy/tx/rx time), batman netlink (neighbours + throughput,
originators + best next hop, selected gateway), wpa_supplicant events (`MESH-PEER-CONNECTED/DISCONNECTED`).

| Function | Behaviour | Default parameters (starting points, tunable) |
|---|---|---|
| Gray-zone control | Per-neighbour state GOOD → MARGINAL → BLOCKED with hysteresis on signal_avg and tx-failure ratio; BLOCKED = peer removed and re-peering suppressed for a hold-down | block: signal < −88 dBm for 5 s or fail ratio > 50 % for 3 s; unblock: signal > −82 dBm for 10 s (re-peering also needs the band's `mesh_rssi_threshold`) |
| Fast-repair trigger | Dead neighbour (inactive > 3 × ELP interval or ≥ 8 consecutive TX failures) → `MESH_PEER_REMOVE` → station gone → batman marks the neighbour dead at its next ELP run (Part A, §6) | hold-down 10 s |
| Never partition | Never block a neighbour if it is this node's only path to any originator | — |
| Per-band health | Detects a band without peers and radio firmware hangs: no TX/RX progress on a band while peers are expected, or a driver-specific sign from the quirk module (mt7915e: mt76's `Message %08x (seq %d) timeout` in the kernel log, ADR-211) (single card = single point of failure, risk N8). linkd detects; `skein-radiod` acts: reloads the card driver via the quirk module (`mt7915e` on the AW7916; both bands restart; `mesh5` again needs its CAC), at most 3 reloads per 10 min, then reboot. Reports to dashboard/metrics | no progress for 10 s; 3 reloads / 10 min; T27: radio recovery ≤ 60 s |
| Path API | `GET /path/<N>`: next hop, band, path throughput, hops; SSE stream of changes; consumers: videod, cotd, dashboard | — |
| Congestion hints | per-band channel busy %, control-airtime %; used by cotd (PLI ×3 slower), videod, gossipd (`LinkSummary`) | — |
| Metrics | all of the above as Prometheus | — |
| Dry-run | log decisions without acting (experiments) | — |

**Driver quirk modules (ADR-063).** `skein-linkd` and `skein-radiod` use nl80211/cfg80211 only. Driver-specific
behaviour — firmware-hang detection, driver reload, coverage-class quirks (mt7915e: one value for both bands, §4.2),
debugfs access — lives in per-driver quirk modules: `mt7915e` (AW7916), `mt7996e` (AW7990), `ath12k` (WLE7002E25).
The card chosen at WPR.1 (ADR-061) selects the module; the rest of linkd/radiod is driver-agnostic.

Peer suppression with SAE (wpa_supplicant runs peering) needs verification (V-NET-8): candidates are
`MESH_PEER_REMOVE` + temporarily raising `mesh_rssi_threshold`, or mac80211 `plink_action block`. Plink timeouts of
255 keep a removed peer from being blocked for 300 s by SAE when it is allowed back. Stability target: ≤ 2 route
changes/min with a marginal link (T15).

**Inactive time, and the stale peer (#367).** A station's inactive time (nl80211) counts from the later of the last
frame received from the peer, its beacons included (every 200 TU, §4.1), and the last ACK of a frame sent to it
(mac80211 `ieee80211_sta_last_active`). mac80211 and wpa_supplicant expire a peer by the same clock
(`mesh_max_inactivity`, 30 s, §4.1). So a station goes inactive only while its peer neither sends nor acknowledges.

A rebooted neighbour, once its band is back, does both with the same MAC (§9). This node may then keep a stale peering
with it: it kept the old instance's station (no CLOSE processed, no 30 s of silence), and the new instance's peering
did not reset it (#278). Then:
- the new card ACKs this node's frames and its beacons refresh the station: inactive time, TX failures and signal look
  fine, so no criterion in the table fires;
- the kernel raises a new peer candidate only for a MAC without a station (mac80211 `mesh_sta_info_get`), so the band
  does not peer again by itself;
- batman hears no ELP from the node over that band (§6.2), and stock batman keeps the stale router in about half the
  reboots until its 200-s purge (§6.1).

**Proposed, to be decided with S4.09 (#67) and its ADR:** a peer whose station looks alive while batman has heard no
ELP from it over that band for 3 × `elp_interval` (the last-seen time in batman's neighbour table; Part A's window,
§6.2) → `MESH_PEER_REMOVE`. Without the station, the new instance's next beacon raises a peer candidate and the band
can peer again. This is also #278's survivor-side reset.

## 14. Gossip protocol (`skein-gossipd`, ADR-046)

Transport: UDP multicast `239.73.0.1:7373` on `br0`, TTL 1, DSCP AF41; protobuf (`crates/skein-proto`); every
packet ≤ 900 B. Delivered by batman's multicast packet type (§8).

**Wire format**

```
UDP payload = "SKG1"                       4 raw bytes: magic "SKG" + protocol version 1 (not protobuf)
            + Envelope (protobuf)          { node_id, boot_id, seq, sent_at_ms, callsign?, bytes body, bytes mac }
mac  = HMAC-SHA256(key, "SKG1" ‖ Envelope with mac = empty) truncated to 16 B   (whole packet, ADR-060)
replay: per sender drop packets whose (boot_id, seq) is not newer than the last accepted
key  = HKDF-SHA256(ikm = mesh passphrase, salt = mesh ID, info = "skein-gossip-v1")
```

| Envelope field | Type | Meaning |
|---|---|---|
| node_id | 1–254 | sender N |
| boot_id | u64 | random per boot; a new boot_id resets the receiver's state for that node |
| seq | u32 | per-boot sequence number |
| sent_at_ms | time | chrony time at the sender |
| callsign | string, optional | used later in ham profiles (L5) |
| body | bytes | the serialized gossip message (below) |
| mac | 16 B | truncated HMAC-SHA256 over `body`; integrity/authentication only, no encryption; on by default, disabled only in ham profiles (L5) |

**Messages**

| Message | When | Content | Size |
|---|---|---|---|
| `NodeAnnounce` | every 10 s ± jitter and on change | hostname, callsign, profile, mounting (`ground` \| `uas`), sw version, primary MAC, interface MACs, capability flags (gateway, video source, SDI, GNSS fix, EUD attached), gateway info (uplink up, bandwidth), position from `skein-cotd` (merged GNSS/EUD position: lat/lon 1e-7 deg, alt, fix type, source gnss \| eud), uptime, health flags | ≈ 250 B |
| `LinkSummary` | every 30 s | per band up to 16 neighbours (node_id, throughput, signal avg, tx-fail ppm, linkd state); channel busy %; control-airtime % | ≤ 600 B |
| `TalkerEvent` | talkspurt start/stop, rate-limited | tg, node_id, ssrc, state (start \| stop), sent_at_ms | small |
| `VideoSource` | every 30 s and on change | HQ/LQ group:port, bitrate, resolution, CoT UID | small |
| `SyncRequest` | sent by a newly appeared node | others re-announce within random 0–3 s, rate-limited | small |
| `RadarEvent` | immediately when a node detects radar on `mesh5` | `{pair, next_pair, sent_at_ms}`; all nodes move `mesh5` to `next_pair` (ADR-060) | small |

Rules:
- Stale after 3 missed intervals, expired after 10. A new boot_id resets the node's entry.
- Duplicate node_id with a different primary MAC → conflict flag (dashboard + ARP probe); never reboot.
  Profile mismatch → dashboard warning.
- Packets with a missing or wrong HMAC are dropped (T30).
- Consumers: dashboard (node table, map, topology, warnings), radiod (dnsmasq hosts file), cotd (EUD-attached flag,
  video sources), pttd (talker names), videod (sources). **Not** used for gateway selection (§11).
- Load ≈ 2.5 KB/s mesh-wide at 50 nodes (estimate; airtime in §12). Convergence: T16.

Why not alfred: all-primary synchronisation grows ≈ N² (≈ 245 KB per 10 s mesh-wide at 50 nodes, estimate); the
few-primaries mode leaves parts of the mesh without a reachable primary stale.

## 15. EU 5 GHz plan (`etsi`, ADR-055)

Source: Commission Implementing Decision (EU) 2022/179 as amended by (EU) 2022/2307, Annex Tables 1–3. The decision
text does not require different channels per mounting; separate channels only came from maximising power per
class. ADR-055 therefore puts every ground node on one 5 GHz DFS mesh.

| Item | `etsi` value |
|---|---|
| `mounting` setting | `ground` \| `uas`; no default — while unset, `mesh24` runs, `mesh5` stays down, dashboard banner |
| `ground` nodes | handheld, worn, tripod relay, and a portable node carried inside a vehicle (there is no vehicle class) |
| `mesh5` band | 5470–5725 MHz, one 5 GHz mesh for all ground nodes |
| Allowed HE40 pairs | 100+104 (5490–5530 MHz), 108+112 (5530–5570 MHz), 132+136 (5650–5690 MHz) |
| Pair selection | uniform per mesh, deterministic from a hash of the mesh ID; radar moves follow the same hashed order (§4.4) |
| Not used | 116+120 and 124+128 (weather radar 5600–5650 MHz, 10-min CAC; may be excluded, assumption A-REG-3); 140+144 (exceeds 5725 MHz); 5150–5250 MHz; 5250–5350 MHz (indoor only); 5725–5875 MHz SRD |
| `mesh5` max EIRP | 27 dBm (500 mW: 1 W limit − 3 dB, because Linux/mt76 has no TPC) |
| DFS | every node is a DFS master (ad-hoc/mesh = master under EN 301 893): CAC 60 s at boot before `mesh5` transmits; in-service monitoring; on radar vacate within 10 s, 30-min non-occupancy, next pair of the same order; no pair left → `mesh5` down, dashboard alarm |
| `uas` (drone-mounted) | `mesh5` off — the EU text says "use for UAS ... not permitted" in 5470–5725 MHz; `mesh24` only |
| `mesh24` | 1+5 HE40 (2402–2442 MHz), 20 dBm (100 mW), every node incl. `uas` |

**Why a hashed pair per mesh.** The EU text says "the DFS mechanism shall ensure that the probability of selecting a
given channel is the same for all available channels ... near-uniform spread of the loading". One fixed pair for
every Skein mesh would break that rule, and a random choice per node would split the mesh. A pair derived from a
hash of the mesh ID keeps all nodes of a mesh together and spreads different meshes uniformly. MIMIT is not
consulted (ADR-068): Skein assumes that this satisfies the uniformity rule (A-REG-2), that the weather-radar pairs
may be excluded (A-REG-3) and that Italy's transposition (PNRF) matches the EU text (A-REG-4).

**In-vehicle interpretation.** A vehicle carries a portable `ground` node in the cabin (user decision). The EU text
allows "installation in road vehicles" in 5470–5725 MHz only as a slave under a fixed master (≤ 200 mW). Skein
assumes that a portable DFS-master `ground` node carried inside a moving road vehicle is not such an installation,
so it runs as `ground` (A-REG-1, ADR-068; risk N12 accepted).

```
  ground nodes (handheld, worn, tripod relay, portable node in a vehicle cabin)            uas node
     G1 ═══ G2 ═══ G3 ═══ G4 ═══ G5                                                          U1
     │      │      │      │      │                                                           │
  ───┴──────┴──────┴──────┴──────┴───────────────────────────────────────────────────────────┴───  mesh24 (all nodes)
  ═══ mesh5: one DFS HE40 pair per mesh (hashed from the mesh ID), ≤ 27 dBm EIRP
```

Consequences:
- `mesh5` is unavailable for ≥ 60 s after every boot and after every radar move (CAC on the new pair); `mesh24`
  carries the mesh meanwhile (REQ-NET-11; T10 excludes CAC). This is one reason `mesh24` is batman's primary
  interface.
- Radar events on moving nodes may cause channel moves (CEPT: DFS may be unreliable in motion) → risk N2. All nodes
  of a mesh follow the same order, so they converge (T24, AT-v1 step 13).
- The mesh-DFS wpa_supplicant patches 010/011/012 (§4.2, V-NET-9) are needed on **all** nodes in v1; without them a
  radar hit can split the mesh.
- Any two ground nodes in range can peer on both bands. Alternating bands still avoids batman V's same-interface
  half-duplex penalty; multi-hop paths that stay on 5 GHz pay it.
- `uas` nodes, and every node during CAC, are reachable only over `mesh24` (100 mW). HE40 occupies half of the
  2.4 GHz band and is forced (patch 301, no 20/40 coexistence fallback; V-NET-14) (risk N7: channel-busy monitoring,
  per-profile width override).
- Misdeclared mounting is a regulatory risk (N9, R17): build-time assertions, runtime validation in radiod,
  dashboard confirmation (T28); a failed validation takes down only the affected band.

## 16. Long links

- **No range target** (ADR-052): ranges are measured and published per band, mounting and antenna — on the WPR and
  OTA bench in v1, in the field in v2.
- **Elevation decides.** First Fresnel zone radius at mid-path, `r = 8.657 · √(d_km / f_GHz)` m (estimates; keep ≥ 60 %
  clear as a rule of thumb):

| Path length | 2.4 GHz r₁ (60 %) | 5.5 GHz r₁ (60 %) |
|---|---|---|
| 1 km | ≈ 5.6 m (≈ 3.4 m) | ≈ 3.7 m (≈ 2.2 m) |
| 5 km | ≈ 12.5 m (≈ 7.5 m) | ≈ 8.3 m (≈ 5.0 m) |

  Earth bulge at mid-path is ≈ 0.4 m at 5 km (k = 4/3), small against the Fresnel zone. Body-worn antennas (≈ 1.5 m)
  cannot keep 60 % of the 2.4 GHz zone clear even at 1 km over flat ground; tripod relays on high ground and
  drone-mounted `uas` nodes (2.4 GHz only) can.
- **Power is capped by EIRP** (20 dBm at 2.4 GHz; 27 dBm at 5 GHz): higher-gain antennas do not raise EIRP (TX power
  is reduced, §4.2) but still improve the receive side of the link budget.
- **ACK timeout / distance:** band settings `mesh24` 5000 m, `mesh5` 3000 m; on mt7915e the coverage class applies
  to both bands of the card, so each node applies the max of the two (5000 m) (§4.2, ADR-063). Larger values cost
  efficiency for every node on the channel; links longer than the setting suffer ACK timeouts and retries.
- **HE ER-SU** (extended-range SU PPDU) is dropped from v1 (ADR-063): on mt76 it is reachable only via debugfs
  `fixed_rate` per peer, which disables rate adaptation, and only on 20 MHz channels. The WPR.9 trial is removed;
  ER-SU is later research (§18).
- Width stays HE40 in v1 (no per-node channel or width override).

## 17. Routing alternatives considered (ADR-051, ADR-137)

One batman-adv mesh is one IP link in RFC 4903's multi-access link model, with one on-link prefix; IP routing is used
only between meshes (ADR-137).

| Alternative | Why not (for Skein v1) |
|---|---|
| **Yggdrasil** | No IPv4 (EUDs and ATAK are IPv4; Skein runs IPv4 only, ADR-180); no multicast (SA, PTT, video); always encrypted (CPU and airtime overhead; encrypted overlays on RF are out of scope, ADR-054); TCP per hop (head-of-line blocking for voice/video on lossy links); RTT metric instead of throughput/airtime; alpha status |
| **Babel** | Needs per-node prefixes or per-client host routes (Gluon's l3roamd), plus a multicast forwarder (`nrlsmf`/SMF, flooding-based, RFC 6621); either way it loses the flat L2 that ATAK multicast and per-node DHCP rely on. Kept as the possible **inter-cloud** protocol if Skein ever exceeds ≈ 50 nodes (LibreMesh pattern below) |
| **OLSRv2**, **BMX7** | L3 routing: loses the flat L2 |
| **802.11s HWMP** | Per-radio path tables, no cross-band failover between `mesh24` and `mesh5` |
| **cjdns** | Encrypted overlay (out of scope on RF, ADR-054) |
| **Reticulum** | Not an IP network; ATAK, Mumble and the EUD stack need IP |
| **Routed per-node prefixes** (Babel or OLSRv2 (RFC 7181, NHDP RFC 6130) between nodes, `/32` on the radio interfaces as RFC 5889 §6.2 says) | EUDs get no router option (REQ-NET-03), so they would lose the rest of the mesh, or need classless static routes (DHCP option 121, RFC 3442), as AREDN's LAN devices do. Skein's TTL-1 multicast (gossip, video) and the ATAK groups would need a multicast router or forwarder. batman-adv's single originator across `mesh24` and `mesh5` with fast repair (ADR-038) and its listener-aware multicast (ADR-042) would be replaced by user-space daemons |
| **Babel over `bat0`** | Every node is one hop away on `bat0`, so the metric sees nothing of the paths below it; the batman-adv FAQ: "do not run any layer3 mesh routing protocol on top of nodes using batman-adv". It duplicates batman-adv (Trellis §8.7 rejects it for the default route) |
| **Host routes for clients** (Gluon's Babel mesh: l3roamd + mmfd) | Two more daemons; the mesh is IPv6-only, and IPv4 clients need clat/plat with "a single exit" (l3roamd README); mmfd forwards multicast "to all other nodes". Gluon removed its Babel mesh as "experimental and unmaintained" (v2025.1) |
| **Multi-link subnet** (one /16 stretched over routed hops) | RFC 4903 §4.1: "A multi-link subnet model should be avoided." It breaks the scope of TTL 1 (§2.2) |
| **NAT per node** | EUDs cannot be reached, and there is no multicast between nodes (Trellis §8.7) |

**Prior art (L2 vs L3, ADR-137)**, sources in 11:

| System | Where it forwards | What IP sees | Source |
|---|---|---|---|
| Wave Relay / Cloud Relay (Persistent Systems) | L2 | one LAN (§1); Cloud Relay: "a Layer 2 abstraction … a single, large IP subnet" | §1; Cloud Relay architecture |
| Silvus | L2, recommended in its MANET primer | the whole network as "a single Layer 2 networking switch", also with "multiple RF channels or even multiple frequency bands within a network" | Silvus, "Introduction to MANET" |
| Rajant Kinetic Mesh | L2 (InstaMesh) | "If it works on Ethernet, it works on Kinetic Mesh®" | Rajant InstaMesh |
| Doodle Labs Mesh Rider | L2 | the network "acts like one big Ethernet switch" | Doodle Labs, "Supported Networking Modes" |
| TrellisWare TSM | no routing: Barrage Relay "eliminates the need for routing protocols" | — (an SDR waveform; permanently out of scope, ADR-033) | TrellisWare Barrage Relay |
| Freifunk Gluon | L2 batman-adv; its experimental Babel mesh (IPv6-only, host routes for clients by l3roamd, multicast by mmfd) removed in v2025.1 | one segment per mesh | Gluon v2025.1 notes, PR #3105, l3roamd and mmfd READMEs |
| LibreMesh | L2 batman-adv clouds + L3 Babel between them | one LAN per cloud: "the entire mesh will look like a single LAN"; Skein's scaling path (below) | "What is LibreMesh?" |
| AREDN | L3 only: Babel, since 4.26.1.0 (OLSR dropped) | a LAN subnet per node (1, 5, 13 or 29 hosts) in the mesh's address space; LAN devices get routes by DHCP option 121 | AREDN release notes, node administration guide, Babel page, announcement |
| Meridian Trellis | L2 batman-adv over 802.11s | one flat IPv4 network (`10.73.0.0/16`, a /16 netmask for clients); rejects routed per-node subnets, NAT per node and, for its default route, Babel over `bat0` (§8.7) | trellis-core `docs/architecture.md` |
| OpenMANET | L2 batman-adv over 802.11s / HaLow | flat; floods multicast | §2 |

**LibreMesh pattern (> ≈ 50 nodes):** split the network into several batman-adv clouds (each a flat L2 with its own
subnet) and route between clouds with Babel; multicast across clouds would need relaying (e.g. `nrlsmf`). The
batman-adv FAQ describes the same split: a batman-adv instance per mesh, and an IP routing protocol on the border
nodes, "which will see each of the batman-adv mesh network like a single link towards the other (border) nodes in that
network". Not planned; noted as the scaling path (ADR-137 item 4).

## 18. Future options (not planned; later phases or kernel work)

- **L4 BLOS / mesh over IP:** batman-adv over WireGuard + VXLAN between distant meshes (the gateway itself is v1).
- **Dual-stack** (ADR-180 item 11, a sketch): a ULA /48 hashed from the mesh ID; node N's /64 (subnet ID N) on its
  `br0`, advertised to its EUD only with router lifetime 0, a route information option for the /48 (RFC 4191) and
  RDNSS (RFC 8106); the /64s routed statically by node ID, with no ND, MLD or router advertisement across `bat0`.
  Needs a new ADR, and ATAK stays IPv4.
- **Per-band airtime metric** (WCETT-style, OGM TVLV carrying per-band airtime sums) — fixes batman V's coarse
  metric for dual-band chains.
- **Per-traffic-class paths** (voice → most reliable band, video → fastest).
- Other kernel ideas: per-hard-interface OGM interval; fisheye/HSLS TTL-scoped OGMs; per-interface broadcast repeat
  count; ELP probe suppression (see §12).
- **Adaptive video encoder** (ADR-064, later task): port TI's out-of-tree Wave5 patches (`OPT_CHANGE_PARAM`
  bitrate and force key frame); then the rate feedback loop returns, possibly with the receiver reports (UDP 5610)
  and queue-delay probes (UDP 5611) dropped from v1.
- **HE ER-SU / 20 MHz long-link option** (ADR-063, later research): on mt76 currently only via debugfs `fixed_rate`
  per peer, which disables rate adaptation; 20 MHz only.
