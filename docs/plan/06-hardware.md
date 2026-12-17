# 06 — Hardware

Three hardware stages:
- **x86 RF bench** (WPR, milestone MR): 3–4 x86 mini PCs + candidate Wi-Fi cards (AW7916 and AW7990 benched; card
  chosen at WPR.1, ADR-061) running the same NixOS modules (`skein.platform = "x86-bench"`). Done **before** the SoM
  gate G1 (ADR-050).
- **v1 bench nodes** (M2–M4): AM67A evaluation kit + one Wi-Fi card (WPR.1 choice) on a powered riser + COTS
  breakouts. No PCB design.
- **v2 carrier** (M5–M6): custom KiCad carrier for the same SoM, two enclosures, battery and USB-PD.

Prices below are rough orientation only (verify at purchase).

## 1. Facts that drive the design

| Fact | Consequence |
|---|---|
| AM67A has **one PCIe Gen3 x1 lane** | One radio card per node: a single dual-band card carries `mesh24` and `mesh5` (ADR-037). A second PCIe device would need a PCIe packet switch |
| MT7921/MT7922 laptop cards do not support mesh point | AP-class card (§1.1) |
| The AW7916 FCC grant has **no 5250–5725 MHz** (no certified DFS); no public EU DoC | Card decided at **WPR.1** among AW7916, AW7990 and Compex WLE7002E25 (§1.1, ADR-061, V-HW-11, N13); AW7916 is the provisional reference for software development; software is driver-agnostic (nl80211 + per-driver quirk modules, ADR-063) |
| AsiaRF **AW7916-NPD**: mini-PCIe; **AW7916-AED**: M.2 A/E-key 3052 (30 × 52 mm); both 3 IPEX (V-HW-8 closed) | 3052 is longer than the common 2230 E-key card → the slot needs a 52 mm mounting point or an adapter (check at G1 / V-HW-9) |
| AW7916 port map (FCC report): ports 1–2 carry 2.4/5/6 GHz (2.4 GHz 2T2R, 5 GHz TX); port 3 is 5/6 GHz RX only ("DFS RX and MRC") | Per node 2 dual-band antennas (ports 1–2) + 1 antenna on port 3; no diplexers on the node (ADR-052); the conducted rig puts diplexers on ports 1–2 and port 3 into the 5 GHz network (§5.3) |
| Card power at 3.3 V: AW7916 3–3.5 A, ~9–10 W max (verify on arrival, N11); AW7990 8.7 W typical, 13.6 W max (~4 A); WLE7002E25 8 W max. No eval kit confirms ≥ 3 A at 3.3 V on its card slot | Eval kits power the card through an externally powered mini-PCIe/M.2 riser (G1, ADR-067); v2 rail sized for the chosen card; heatsink / thermal pad; dominant power consumer (N6) |
| Mainline driver `mt7915e` since Linux 5.18 (PCI ID 14c3:7906); firmware `mt7916_wm`/`wa`/`rom_patch` (+ `eeprom`) | Same driver on the x86 bench and the SoM; pin `linux-firmware` (§3.2) |
| Wave5 encodes H.264/H.265 only; 1080p60-class | H.264 only (ADR-028); fixed bitrate ladder in v1; LQ scaled on the CPU (libyuv NEON) (ADR-064, R4) |
| SDI bridge outputs MIPI CSI-2 over a 50-pin 0.5 mm FFC (§4.3) | Adapter to the kit's CSI connector + GS2971A driver port to TI CSI-RX (V-HW-3) |

### 1.1 Wi-Fi card (decision at WPR.1, ADR-061)

| | AsiaRF AW7916-NPD/AED | AsiaRF AW7990-NPD/AED | Compex WLE7002E25 |
|---|---|---|---|
| Chipset / driver | MT7916, mt76 `mt7915e` | MT7990 + MT7976CN (Wi-Fi 7), mt76 `mt7996` | QCN6224/QCN9274, `ath12k` |
| Form factor | NPD mini-PCIe; AED M.2 3052 | NPD mini-PCIe; AED M.2 A+E (size verify) | mPCIe (WLTE7002E25 = M.2 3052) |
| Antenna ports | 3 IPEX (port map above); connector likely MHF1/U.FL (verify by eye) | 3 IPEX | 2 U.FL (dual-band) |
| FCC grant | TKZAW7916-NPD (AED added 2024-12-25): 2412–2462, 5180–5240, 5745–5825, 5845–5885 MHz (+6 GHz indoor client); no 5250–5725 MHz → DFS not certified; max antenna gain 5 dBi (dipole) | TKZAW7990-AED (2026-03-20): includes 5260–5320 and 5500–5720 MHz with DFS reports | TK4WLE7002E25 with a "Master DFS" test report |
| EU documents | no public EU DoC / EN 301 893 / EN 300 328 v2.2.2 report; requested (V-HW-11) | requested (V-HW-11) | requested (V-HW-11) |
| Power | 3.3 V at 3–3.5 A, ~9–10 W max | 8.7 W typical, 13.6 W max (~4 A at 3.3 V) | 8 W max |
| Linux | most mature mesh driver; radar detection in mainline; known issues §3.2 | firmware in `linux-firmware` unconfirmed | needs Compex-only `board.bin`/`regdb.bin`; little ath12k mesh field history |
| Price | ~EUR 35 landed (estimate) | ~US$48 | ~EUR 82 at Techship (EU stock) |
| WPR | benched | benched | not benched; documents requested |

- Procedure: request from AsiaRF (AW7916, AW7990) and Compex (WLE7002E25) the signed EU DoC + EN 301 893 (master DFS)
  + EN 300 328 v2.2.2 reports (V-HW-11); bench AW7916 and AW7990 in WPR (power, mesh stability, DFS); choose at WPR.1.
- AsiaRF lists the AW7916-NPD as 5 GHz 3T3R and the AED as 2T3R; the FCC port map shows 5 GHz TX on ports 1–2 only
  (verify on arrival, N11).
- wpa_supplicant mesh does a normal CAC (no background/zero-wait DFS for mesh), so the RX-only port 3 brings no
  zero-wait DFS in mesh.
- Not chosen: Wallys DR7915/7916 (no FCC grant), AW7915 family (no DFS bands), single-band QCA cards.

## 2. Decision gate G1 — SoM / evaluation kit

G1 takes place **after milestone MR** (x86 RF bench done), so the radio stack is already proven on the WPR cards and
the card is chosen (WPR.1) when the first kit arrives.

### 2.1 Must-have (pass/fail) for the eval kit
1. AM67A (not AM67 without the A, not AM62A).
2. A **PCIe Gen3 lane reachable from a mini-PCIe or M.2 slot** (or via an adapter); card power via an externally
   powered riser is acceptable (ADR-067; V-HW-1 closed). No candidate confirms ≥ 3 A at 3.3 V on its card slot (TQ
   MBa67xx mPCIe: 1.1 A max; PHYTEC/Ezurio: not published), so v1 nodes power the card through the riser.
3. USB 2.0 host port for the CM108 audio interface (a hub is acceptable).
4. A MIPI CSI-2 connector with ≥ 2 lanes (4 preferred) usable for the SDI bridge (adapter allowed).
5. A USB port that can run in **device (gadget) mode**, preferably USB-C DRP.
6. UART + spare GPIO (PPS) on a header.
7. Serial console and JTAG access.
8. Carrier schematics available (needed to wire adapters and later to design v2).
9. An Ethernet port (gateway WAN uplink, ADR-043; also dev access).

### 2.2 Scoring (weights from project priorities)

| Criterion | Weight | How to score (0–5) |
|---|---|---|
| Mainline Linux / U-Boot support | 35 % | DT for SoM+kit upstream or in flight; U-Boot upstream; vendor patch count on top of the latest stable kernel (ADR-062) |
| Vendor docs / schematics | 25 % | Kit schematic, SoM pinout/footprint, reference carrier design files (KiCad/Altium) |
| Size / weight of the SoM | 20 % | Area and height (handheld matters) |
| Price / availability | 20 % | SoM + kit price, stock at distributors, lead time |

### 2.3 Candidates (known facts; fill the rest during G1)

| | PHYTEC phyCORE-AM67x | TQ TQMa67xx / TQMa67xxL | Ezurio Carbon AM67 |
|---|---|---|---|
| Form factor | 39 × 55 mm, 2 × 160-pin board-to-board connectors | 64 × 34 mm HDI connector or 44 × 44 mm LGA | OSM-MF 45 × 30 mm, solder-down LGA (476 pins) |
| Kit | phyBOARD-AM67x ≈ $425: mini-PCIe X17 (PCIe Gen3 → AW7916-NPD there), M.2 E-key (SDIO/USB only, no PCIe), 4x CSI (phyCAM-M, 30-pin Hirose), audio, USB-C DRP, XDS110 JTAG, 12 V | STKa67xx: mPCIe (MBa67xx: 1.1 A max at 3.3 V), 4x CSI, audio, USB-C OTG, 2x USB3 | Generic OSM EVK + interposer variants |
| BSP | Yocto; Linux 6.18.38 / U-Boot 2026.01 listed | Yocto BSP (version: verify) | Yocto, Buildroot, Debian |
| RAM / eMMC | 4–8 GB / 32–128 GB | up to 8 GB ECC / up to 128 GB | 4–8 GB / 16 GB+ |
| Status | available | available (verify) | samples; shipping Q4 2026 |
| To verify | mainline DT status; riser fit on X17; phyCAM-M → SDI bridge adapter (V-HW-3); Ethernet port; schematic availability | mainline DT status; which slot carries PCIe; riser fit; CSI connector type (V-HW-3); Ethernet port; schematic availability | same as TQ + slot power (not published) + OSM carrier references |

### 2.4 G1 procedure
1. Desk research to fill the table and score (WP3.1), including which slot carries the PCIe Gen3 lane, the powered
   riser path and card fit.
2. Order **one** kit of the top candidate (plus one card of the WPR.1 choice in the matching form factor, a powered
   mini-PCIe/M.2 riser and adapters).
3. Smoke test (WP3.2): vendor image boots; then a Skein mainline-based kernel boots; the card enumerates (AW7916:
   14c3:7906) and runs both bands with the WPR configuration under sustained TX without resets (3.3 V riser rail
   measured); Ethernet works; USB gadget works; CM108 enumerates; CSI connector pinout confirmed against the SDI
   bridge.
4. Record the decision in a new ADR superseding ADR-006, then order 5 more kits.
5. If the smoke test fails on a must-have, try the next candidate.

## 3. x86 RF bench (WPR)

Purpose (ADR-050): prove the radio stack on real RF before the SoM gate. 3–4 x86 mini PCs with AW7916 and AW7990
cards run the same NixOS modules as the radios (`skein.platform = "x86-bench"`). Scope (WPR): card comparison
(AW7916 vs AW7990: power incl. HW-M1, mesh stability, DFS) feeding the card decision at WPR.1 together with the vendor
documents (V-HW-11); mt76 soak on both bands, DFS on the `mesh5` pairs (every `ground` node a DFS master: CAC, radar
moves, V-NET-9), multicast with real ATAK/iTAK via phone USB-C Ethernet adapters, airtime, MTU, fast-repair on air.
HE ER-SU is dropped from v1 (ADR-063). The bench stays as a regression rig after MR.

### 3.1 Configurations (choose later)

| Option | Platform | Card | Cost (estimate) | Notes |
|---|---|---|---|---|
| A | Protectli VP2430e (Intel N150, M.2 E-key PCIe, 12 V) | AW7916-AED | ~EUR 3,000–3,100 for 4 nodes + spare card + antennas + adapters | vendor-tested combination |
| B | CWWK N150 fanless | AW7916-AED via AsiaRF ACM2BM-2E1 (M-key → E-key adapter) | ~EUR 1,750–1,850 | buy one first (slot power and fit, V-HW-9) |
| C | used PC Engines APU2 | AW7916-NPD (mini-PCIe) | ~EUR 1,200–1,500 | platform is end-of-life |

The totals are comparable: each covers 4 nodes + spare card + antennas + adapters. AW7990 cards for the comparison
(~US$48 each) and powered risers are extra. Batteries and DC-DC converters for field use (§3.4) are extra: ~EUR
120–150 per node (estimate).

Avoid:
- CNVi-only M.2 E-key slots (e.g. NUCs): no usable PCIe for a discrete card.
- 19 V thin clients (Wyse 5070, Futro S740): do not match the 12 V field power below.
- mSATA-only or USB-only mini-PCIe slots: no PCIe lane.

Check on every platform: slot power and mechanical fit (V-HW-9), incl. the AW7990 (up to ~4 A at 3.3 V; powered riser
otherwise).

### 3.2 Cards on Linux
- MT7916: mainline since Linux 5.18, module `mt7915e`, PCI ID 14c3:7906.
- Firmware `mt7916_wm`, `mt7916_wa`, `mt7916_rom_patch` (+ `eeprom`) from `linux-firmware` — pin the version in the
  flake (same pin on x86 bench and SoM).
- Known issues (risk N1): firmware timeouts (mt76#690), ASPM-related panics (mt76#886) → `pcie_aspm=off`, beaconing
  problems (mt76#912). Mitigations: WPR soak on both bands, hardware watchdog + driver reload.
- AW7990: module `mt7996`; firmware in `linux-firmware` unconfirmed. WLE7002E25: `ath12k` with Compex-only
  `board.bin`/`regdb.bin`. Driver-specific behaviour lives in per-driver quirk modules (mt7915e, mt7996e, ath12k;
  ADR-063).
- 72 h soak pass criteria: no outage > 5 s, ≤ 1 peer drop per hour per link at stable attenuation, 0 kernel panics,
  0 unrecovered firmware hangs.

### 3.3 Phones on the bench
RTL8153 USB-C Ethernet adapters with PD pass-through: plug-and-play on iPhone 15+ (iOS 17) and on Android. On the x86
bench the EUD attaches over Ethernet; the USB gadget path is tested on the SoM (WP7).

### 3.4 Field power
12.8 V 20 Ah LiFePO4 pack + 12 V buck-boost converter per node; ~12–18 W per node → ~13–19 h.

## 4. v1 bench bill of materials

### 4.1 Per node (×6; SDI parts ×2 in total)

| Item | Qty/node | Notes |
|---|---|---|
| AM67A eval kit (G1 winner) | 1 | incl. 12 V PSU, console cable |
| Wi-Fi card chosen at WPR.1 (§1.1; AW7916-NPD/AED provisional), form factor matching the kit's PCIe slot (PHYTEC: mini-PCIe X17 → NPD) | 1 | add heatsink |
| Externally powered mini-PCIe/M.2 riser | 1 | card power; rated for the chosen card (AW7916 3–3.5 A, AW7990 ~4 A max at 3.3 V) (ADR-067) |
| Dual-band 2.4/5 GHz omni antennas | 3 | ports 1–2 (2.4/5 GHz) + port 3 (5 GHz RX; dual-band antenna acceptable); WLE7002E25 has 2 ports; bundled antennas ≈ 5 dBi = default `antenna_gain_dbi` (verify, `05` §2.2); AW7916 FCC max 5 dBi |
| IPEX → SMA pigtails | 3 | AW7916 connector likely MHF1/U.FL (verify by eye) |
| GNSS: u-blox NEO-F10T on ArduSimple simpleGNSS Timing (~EUR 149, PPS 10 ns, SMA, CE docs) on bench nodes; SparkFun NEO-F10N breakout (~EUR 40, PPS 30 ns) for cheap prototypes | 1 | UART + PPS to kit header; PPS is 3.3 V → `pps-gpio` (V-HW-6 closed) |
| Active L1/L5 GNSS antenna (u-blox ANN-MB5 class) | 1 | GPS L5 is pre-operational (Galileo E5a / BeiDou B2a used) |
| NATO 6-pin audio adapter board: CM108-class USB audio + preamp + earphone amp + NATO 6-pin receptacle (U-283/U class) | 1 | ADR-066: mic input for low-impedance dynamic mics (5–150 Ω), no DC bias, 40–60 dB low-noise preamp; earphone drive 10 Ω–1 kΩ; PTT (pin C) → CM108 GPIO; 3.3 V current-limited accessory power (pin E or F, V-HW-10), switchable; jumper-selectable U-174 wiring |
| Microchip 24AA02E48 EUI-48 EEPROM, small I²C breakout | 1 | globally administered host-side USB MAC (ADR-065) |
| SDI→MIPI CSI-2 bridge + FFC adapter | 2 total | two video sources (max per mesh); AT-v1 source is node A; sourcing at WP5.1 (§4.3, V-HW-3, V-HW-7) |
| USB-C cables (EUD), microSD cards | 2 | |

### 4.2 Shared

| Item | Qty | Notes |
|---|---|---|
| Nexus TP-120 headsets (U-174/U plug: 4 contacts, no PTT) | 2–3 | include one dynamic-mic and one electret-mic type |
| In-line PTT with NATO plug: U-94/A (passive, for ~150 Ω dynamic NATO mics) or DISCO32 Constant Able NATO (powered, auto dynamic/electret sensing, needs accessory voltage ≥ 3.3 V) | 1 per headset | headsets connect to the NATO 6-pin adapter through it (ADR-066) |
| SDI source: HDMI→3G-SDI converter + HDMI camera (or a 3G-SDI camera) | 1–2 | lets any HDMI source feed the SDI path |
| Android phone (USB-C) with ATAK-CIV + Vx plugin + Mumla (best-effort) | 1 owned (+1 optional) | second Android allows Android↔Android tests; mobile data off while using Skein (ADR-065) |
| iPhone 15 or newer (USB-C), iOS 18+, with iTAK and "Mumble (new)" (backup Wumble, iOS 26.5+) | 1 owned | iTAK via the node-local CoT TCP endpoint (ADR-065) |
| Lab Ethernet switch + laptop (test controller, metrics collector) | 1 | |
| 12 V LiFePO4 packs for portable OTA/field use of eval kits | 3–6 | |
| Ethernet uplink with internet: router (or Starlink in the field) | 1 | gateway tests; AT-v1 uses two gateways (A, D) → ≥ 2 uplink ports |

### 4.3 SDI bridge (ADR-067)

- Output connector: Würth 68715014522, 50-pin 0.5 mm FFC: two 4-lane CSI-2 ports (bitstreams drive one), one I2C
  bus, 3.3 V input.
- BeagleY-AI: Capable Robot 22→50-pin flex (CR7EWV, ~US$10) carries 2 lanes — enough for 1080p30/720p60 at
  594 Mb/s/lane. PHYTEC phyBOARD: phyCAM-M (30-pin Hirose) → custom adapter.
- Driver: Antmicro's GS2971A driver is out-of-tree and must be ported to UYVY8_1X16 media-bus codes (check chroma byte
  order).
- Gateware: rebuilding bitstreams needs Lattice Diamond 3.12 (proprietary, free licence); prebuilt bitstreams for
  1080p60/1080p30/720p60 exist.
- Sourcing decided at WP5.1 (V-HW-7):
  1. Capable Robot CR7XG9 (US$285, stock unverified).
  2. PCBA from Antmicro files (~US$200–350/unit at 5–10 units).
  3. Antmicro open-FPGA SDI-MIPI Video Converter (CrossLink-NX, DDR3L, fully open toolchain; candidate for a future
     hardware LQ scaler).

## 5. Test equipment (nothing owned at start)

### 5.1 Workbench essentials
- Programmable bench PSU with current logging (2 channels) — power-per-block measurements.
- Digital multimeter, soldering station + hot air, consumables.
- Oscilloscope (≥ 100 MHz, 4 ch) and logic analyzer (≥ 8 ch) — PPS, I2S, GPIO, bring-up.
- USB power/PD meter (v2 PD work).

### 5.2 RF (2.4 and 5 GHz only)
- Handheld spectrum analyzer to 6 GHz (tinySA-Ultra class) — quick checks.
- SDR receiver (ADALM-Pluto / HackRF class) — spectrum and waterfall at 2.4 and 5 GHz.
- USB RF power sensor to 6 GHz — conducted TX power per band against the TX power formula (`05` §2.3; configured power
  is the total across chains, ADR-063).
- Packet capture: spare MT7916 or MT7915 card in monitor mode + Wireshark (both bands).

### 5.3 Conducted test rig (repeatable topologies; legal anywhere)

Goal: 6 nodes, both bands, arbitrary topologies and per-band fades under software control.

```
 node X card port 1 ── diplexer ─┬─ 2.4 GHz ── fixed pads ── 2.4 GHz splitter/combiner tree ── programmable attenuators (per path) ── … other nodes
                                 └─ 5 GHz ──── fixed pads ── 5 GHz splitter/combiner tree ──── programmable attenuators (per path) ── … other nodes
 node X card port 2 ── diplexer ── (same, into the same two networks)
 node X card port 3 ── fixed pads ── 5 GHz splitter/combiner tree (5/6 GHz RX only, no diplexer)
 each node inside an RF shield box (≥ 80–100 dB isolation), radios at minimum TX power
```

- Ports 1–2 carry **both bands** (FCC port map, ADR-067). Per node, each goes through a 2.4/5 GHz diplexer into **two
  separate attenuator networks** (one per band); port 3 (5/6 GHz RX only) connects directly to the 5 GHz network (no
  longer terminated), so the 5 GHz network takes 3 inputs per node.
- Per-band control: a path can be faded or cut on one band only (e.g. AT-v1 step 10 fades the 5 GHz path C–D while
  traffic continues on 2.4 GHz).
- All nodes are `ground` and share one `mesh5` DFS pair (`05` §3.2), so every cabled path carries a 5 GHz link.
- Radar events for DFS tests are injected (hwsim / mt76 debugfs, T24), not generated with an RF source; the whole mesh
  must move to the next pair of the hashed sequence while `mesh24` keeps traffic flowing (AT-v1 step 13).

| Item | Qty (initial) | Notes |
|---|---|---|
| RF shield boxes with filtered feedthroughs (USB, power, Ethernet) | 6 | without shielding, leakage bypasses the attenuators |
| 2.4/5 GHz diplexers, SMA | ~12 | 2 per node (ports 1–2); ~1 dB loss (e.g. Compex SMA-DP class 0.9/1.3 dB, or WodaPlug DPX-2G5G) |
| Hobby-grade programmable attenuators (~EUR 150 each, USB, to 6 GHz) | 10–16 in total, on both band networks | per inter-node path to be varied; scriptable from the `skein-sim` bench driver; verify accuracy/isolation of the cheap units on arrival |
| Fixed attenuators 10/20/30 dB, 2.4–6 GHz | ~30 per band network | protect inputs, reduce needed isolation |
| Power splitters/combiners 2–6 GHz, 2/4/8-way | 2 sets | one network per band (2.4 GHz, 5 GHz) |
| Low-loss SMA cables, 50 Ω terminations, adapters | set | |

Diplexers (~12 × EUR 30–60) + hobby-grade programmable attenuators on both networks (10–16 × ~EUR 150 ≈ EUR
1.5–2.5k) (estimate; ADR-067 supersedes the ADR-060 item 7 split options).

Design rules: run radios at minimum TX power on both bands; keep total path loss (incl. ~1 dB diplexer loss) within
each radio's dynamic range on both bands; verify isolation per band by turning a path's attenuator to maximum and
confirming loss of link on that band only.

### 5.4 Over-the-air and field
Tripods/masts (2–6 m), higher-gain dual-band omnis (gain lowers TX power through the formula, so EIRP stays at the
limit; must stay within the chosen card's certified antenna conditions, V-HW-11; AW7916 FCC max 5 dBi dipole), cable
runs, 12 V vehicle power adapters (a vehicle carries a portable `ground` node in the cabin; `05` §3.3, A-REG-1),
weatherproof boxes for eval kits. Ranges are measured on WPR and the OTA bench in v1 (published); field measurements
follow in v2.

## 6. Measurements to take (WPR, M2/M3)

Radio measurements start on the x86 bench (WPR) and are repeated on the SoM (WP4).

| ID | Measurement | Purpose |
|---|---|---|
| HW-M1 | Power draw per block: SoM idle/encode; Wi-Fi card (AW7916 and AW7990 on WPR) idle / RX / TX per band and with both bands active, at several TX power levels, on the riser rail; SDI bridge; GNSS; audio | card decision (WPR.1); v2 power budget (§7.2), 6–8 h runtime target, N6 |
| HW-M2 | Throughput vs path loss per band on each profile channel: `mesh24` 1+5; `mesh5` DFS pairs 100+104, 108+112, 132+136 (rig) | simulator link model; published range figures per band and antenna (ADR-052) |
| HW-M3 | Sensitivity per MCS per band (rig); no HE ER-SU (dropped from v1, ADR-063) | coverage planning |
| HW-M4 | Boot time breakdown (ROM → `mesh24` mesh up), plus `mesh5` timing: CAC start/end (60 s) and `mesh5` join after boot | REQ-HW2-04, T10; AT-v1 step 1 (`mesh5` up ≤ 60 s after `mesh24`) |
| HW-M5 | Thermal: Wi-Fi card and SoM temperatures under sustained dual-band TX (open air, shield box, enclosure) | thermal pad and enclosure design; N6, R19 |
| HW-M6 | Encoder: latency, CPU and quality on the fixed ladder (HQ 1080p30 @ 3 Mb/s, option 720p60 @ 3 Mb/s; LQ 640×360 @ 15 fps @ 0.5 Mb/s); CPU cost of libyuv LQ scaling (ADR-064) | video settings |

## 7. v2 carrier board (Skein carrier rev A)

### 7.1 Blocks

| Block | Plan |
|---|---|
| SoM socket/footprint | G1 winner; start from vendor reference carrier |
| Radio | WPR.1 card (AW7916 reference) in M.2 E-key (3052 length) or mini-PCIe; 3.3 V rail sized for the card (AW7916 ≥ 3.5 A; AW7990 13.6 W max ≈ 4 A); thermal pad to enclosure |
| Antennas | 2 dual-band SMA (ports 1–2) + 1 SMA for port 3 (5 GHz RX; dual-band antenna acceptable) + 1 GNSS SMA (AW7916 port map; WLE7002E25 has 2 ports); no diplexers; spacing ≥ λ/2 (6 cm at 2.4 GHz, 2.7 cm at 5.5 GHz); isolation target ≥ 25 dB (verify) |
| GNSS | u-blox L1/L5 module on-board, SMA, LNA bias, PPS → SoC GPIO; filtering against the 2.4/5 GHz TX |
| Audio | I2S codec (TLV320AIC32xx class) with the v1 NATO front end (ADR-066): 40–60 dB low-noise preamp for low-impedance dynamic mics (no DC bias), earphone amp (10 Ω–1 kΩ), PTT (pin C) → GPIO; NATO 6-pin audio receptacle (U-283/U class, accepts U-329/U and U-229/U) with 3.3 V current-limited accessory power (pin E or F, V-HW-10), switchable in the dashboard; jumper-selectable U-174 wiring |
| MAC EEPROM | Microchip 24AA02E48 EUI-48 on board (globally administered host-side USB MAC, ADR-065) |
| SDI | copy Antmicro bridge (GS2971A + CrossLink) as on-board section, HD-BNC |
| USB-C EUD | USB 2.0 device + PD controller with DRP and data-role swap (TI TPS6598x class, Linux `tipd`), buck-boost source 5–20 V, configurable limit |
| Power input | 8–28 V: ideal-diode reverse protection, surge stopper, INA2xx monitor |
| PRC-148/152 battery | reuse the community design (ADR-067, R23): KiCad battery board github.com/mattronix/battery-board (CERN-OHL-W-2.0: battery-side fuse; radio-side P-FET reverse polarity + 5 mΩ shunt + INA226) and the twist-lock mechanics of the OpenMANET enclosures repo (CC BY-NC 4.0 → licence compatible with CERN-OHL-S requested from the authors; reference only until granted) |
| Controls | Volume encoder with push (mute); talkgroup encoder 16 detents; both via Linux `rotary-encoder` DT |
| Status LED | RGB: blue booting, yellow running/no neighbours, green neighbours, orange low battery, purple updating, red fault |
| Ethernet | sealed Ethernet field connector (gateway WAN uplink, ADR-043) |
| Debug | UART header, JTAG, boot-mode switch, dev Ethernet |

Connectors per REQ-HW2-05 become 4 SMA = 2 dual-band radio (ports 1–2) + 1 port-3 radio + 1 GNSS, the NATO 6-pin
audio receptacle (replaces the TJT-120 jack, ADR-066), plus the sealed Ethernet field connector (gateway WAN);
Ethernet for debug stays available as well.

### 7.2 Power budget (estimate; replace with HW-M1)

| Block | Typical |
|---|---|
| AM67A SoM incl. encode | 2–3 W |
| Wi-Fi card dual-band (`mesh24` + `mesh5`): AW7916 (AW7990: 8.7 W typical) | 5–9 W |
| SDI section (when on) | 0.5–1 W |
| GNSS + audio + misc | 0.3–0.5 W |
| **Total (no EUD charging, AW7916)** | **≈ 8–13 W** |

70 Wh PRC pack → ~5.5–9 h. Target **6–8 h** (ADR-052, REQ-HW2-03): on ~70 Wh this means an average ≤ 8.5 W with
"moderate traffic" = 10 % PTT duty + PLI + 1 LQ video viewer + both bands active. The low end of the estimate misses
it, so measure early (HW-M1, already on WPR). Mitigations: lower TX power (high-gain antennas already reduce it, `05` §2.3),
power-save, compare card draw on WPR (AW7916 vs AW7990, HW-M1) before the WPR.1 decision, SDI section power-gated when
the node is not a video source, EUD charging limit.

### 7.3 Design flow
KiCad (current stable) → reference designs → schematic review checklist → controlled-impedance stackup (PCIe, USB, CSI-2, SDI)
→ JLCPCB/PCBWay PCBA → bring-up checklist per block (power rails, console, eMMC boot, PCIe, USB, CSI, audio, PD) → DT in the flake.
Enclosures: Hammond-style die-cast aluminium (handheld: small; relay/tripod: larger with N/SMA bulkheads), enclosure as heat sink.
