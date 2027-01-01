# 05 — Regulatory Profiles

> Not legal advice. Every limit below must be checked against the current ETSI harmonised standards, EU decisions
> and the Italian national frequency plan (PNRF) — and, for the later profiles, FCC rules — before transmitting.
> Items marked (verify) are known gaps; open `V-*` items are listed in §7; recorded assumptions `A-REG-*` in §3.6.

## 1. Principles

- **v1 supports only the `etsi` profile** (EU, Italy as reference) (ADR-039). `fcc` and `ham-us` are later work
  (phase L5, Appendix §6); `ham-it` is dropped permanently (§6.3).
- **One 5 GHz plan for all ground nodes** (ADR-055, Rev 2.1; supersedes the mounting-class table of ADR-039): every
  `ground` node uses one DFS mesh in 5470–5725 MHz; the 40 MHz pair is chosen per mesh from a hash of the mesh ID.
- **Profiles are data**: Nix attribute sets compiled into the image (ADR-026). `skein-radiod` applies them at runtime;
  no regulatory value is hard-coded in a daemon.
- **Checked twice**: Nix assertions at build time (profile data) and `skein-radiod` validation at runtime (profile +
  node settings + loaded regdb + driver read-back) (§4).
- **The kernel regulatory database is the ceiling.** A profile is always equal to or stricter than the loaded regdb.
  The regdb does not know the antenna; the TX power formula (§2.3) adds antenna gain and feed loss.
- **The operator declares the mounting** (`ground` | `uas`). Skein cannot detect whether a node is drone-mounted, so
  compliance depends on a correct declaration (risks N9, R17). There is no default: while unset, only `mesh24` runs
  (§5.4). The dashboard requires an explicit confirmation (§5.3); the mounting is shown in the dashboard header and
  announced in gossip (`NodeAnnounce`).
- **There is no vehicle class.** A vehicle carries a portable `ground` node in the cabin (user decision). Such a node is
  assumed not to be an "installation in road vehicles" (A-REG-1, §3.6; risk N12 accepted).
- **Regulatory questions are not put to MIMIT** (owner decision, ADR-068); the open points are recorded as assumptions
  A-REG-1..4 (§3.6).
- **Conformity assessment is out of scope permanently** (ADR-033, reaffirmed by ADR-068): the operator who puts the
  equipment into service is responsible (§3.7). The Wi-Fi card is chosen at WPR.1 on the basis of the vendors'
  certification documents (ADR-061, V-HW-11).

## 2. Data model

### 2.1 Profile (Nix)

```nix
skein.profiles.etsi = {
  regdomain         = "IT";          # ISO alpha2 for cfg80211; v1: IT only (other EU country codes later)
  regdb             = "upstream";    # "upstream" (v1, stock wireless-regdb) | "skein-ham" (L5, custom signed) (§5.1)
  crypto            = true;          # SAE + CCMP-128 + PMF required (ieee80211w=2) on both mesh interfaces
  callsignId        = false;         # clear-text callsign identification (ham profiles only)
  hamTrafficWarning = false;         # warn (never block) on encrypted user traffic (ham profiles only)
  gatewayAllowed    = true;          # Ethernet uplink / batman gw_mode server permitted (ADR-043)

  mountings = {                      # node setting `mounting` (§2.2); no default
    ground = { mesh24 = true; mesh5 = true;  };   # handheld, worn, tripod relay, portable node inside a vehicle
    uas    = { mesh24 = true; mesh5 = false; };   # drone-mounted: 5470–5725 MHz "use for UAS ... not permitted"
  };

  bands.mesh24 = {                   # every node incl. uas; batman primary hard interface
    channel = 1; widthMHz = 40;      # HE40: channels 1+5 = 2402–2442 MHz
    maxEirpDbm = 20; maxEirpMw = 100;                                 # EN 300 328: 20 dBm = 100 mW (from S3.05, ADR-083)
    maxConductedDbm = null; dfs = false; cacS = 0;   # null: no conducted cap (EU limits are EIRP)
  };
  bands.mesh5 = {                    # ground nodes only; one 5 GHz DFS mesh per mesh ID
    allowedPairs     = [ [ 100 104 ] [ 108 112 ] [ 132 136 ] ];   # 5490–5530, 5530–5570, 5650–5690 MHz
    channelSelection = "hash(meshId)";   # per-mesh order of allowedPairs (§3.4)
    widthMHz         = 40;
    maxEirpDbm       = 27;           # 500 mW: 1 W limit − 3 dB, Linux/mt76 has no TPC (EN 301 893 Table 2: 27 dBm)
    maxEirpMw        = 500;          # the same limit as the EU decision and the regdb write it (from S3.05, ADR-083)
    maxConductedDbm  = null;
    dfs = true; cacS = 60;
  };

  mesh = {                           # 802.11s link settings that are profile data (ADR-040)
    beaconIntTU      = 200;
    basicRatesMbps   = [ 6 12 24 ];  # 802.11b rates disabled
    mcastRateMbps    = 24;
    rssiThresholdDbm = { mesh24 = -80;  mesh5 = -82;  };
    distanceM        = { mesh24 = 5000; mesh5 = 3000; };  # coverage class: one value per card = max of the two (ADR-063)
    maxPeerLinks     = 16;
    plinkTimeouts    = 255;          # ms: retry / confirm / holding (wpa_supplicant dot11Mesh*Timeout)
    maxInactivityS   = 30;
  };
  batman = { origIntervalMs = 1000; elpIntervalMs = { mesh24 = 1000; mesh5 = 1000; }; };
  gossipIntervalS = 10;
};
```

- `bands.mesh24.channel` is the primary 20 MHz channel; the 40 MHz pair is `channel` + the channel 4 numbers above
  (HT40+/HE40). Each `allowedPairs` entry is `[ primary secondary ]`.
- `channelSelection = "hash(meshId)"`: `mesh5` has no fixed channel; all nodes of a mesh derive the same ordered pair
  sequence from the mesh ID (§3.4).
- Not in `allowedPairs`: the weather-radar pairs 116+120 and 124+128 (touch 5600–5650 MHz, 10-min CAC; excluded under
  A-REG-3) and 140+144 (exceeds 5725 MHz).
- `maxConductedDbm` (per band, optional; `null` = no cap): conducted power cap at the card port. `etsi` limits are EIRP
  only; `fcc` sets 30 dBm (§6.1, ADR-068).
- `maxEirpDbm` and `maxEirpMw` (per band; both set or both `null`): the EIRP limit in dBm, as the harmonised standards
  state it and the TX power formula uses it (§2.3), and in mW, as the EU decision and the regulatory database write it.
  A11 compares the loaded regdb with the mW form; A17 checks that the two agree to the whole dB (ADR-083; the field
  arrives with S3.05).
- `mesh.distanceM` sets the coverage class (`iw phy set distance`, supported on mt7915e; only ACK/CCA timeouts change).
  It applies to both bands of the card, so `skein-radiod` sets one value per node: the max of the two band settings
  (5000 m with the values above) (ADR-063; V-NET-2 closed). At most 114 750 m, coverage class 255 (A18, ADR-210).
- No per-node channel or width override in v1.
- Settings that never vary by profile (`mesh_fwding=0`, `mesh_nolearn`, fixed channels, MTU 1560, fq_codel/AQL,
  batman options other than the timers) are specified in `04-networking.md`.

### 2.2 Node settings (`/persist/skein/node.toml`)

```toml
[node]
profile  = "etsi"            # only value in v1
mounting = "ground"          # ground | uas — required, no default (unset: mesh24 only, §5.4)

[mesh]
name = "alpha"               # mesh ID skein-<name> on both bands; also selects the mesh5 pair sequence (§3.4)

[radio.mesh24]
antenna_gain_dbi = 5.0       # antenna gain on this band, >= 0; default 5 dBi (bundled antennas, verify)
feed_loss_db     = 0.0       # cable + connector loss between card port and antenna; default 0, 0–3 dB
# tx_power_dbm   = 12        # optional request (total of all chains); omitted = highest allowed

[radio.mesh5]
antenna_gain_dbi = 5.0
feed_loss_db     = 0.0
```

- All fields are edited in the dashboard; a mounting change goes through the confirmation dialog (§5.3).
- Key names and layout must match `07-software.md` §9 (runtime configuration file).
- `feed_loss_db` is capped at 3 dB: an overstated feed loss raises TX power one-for-one (formula below), so the cap
  bounds the possible EIRP excess to 3 dB.
- Changing the mesh name changes the mesh ID on both bands and therefore the `mesh5` pair (new CAC, §3.4).

### 2.3 TX power formula

Per node and per band (`mesh24`, `mesh5`):

```
tx_total_dBm = min( requested, card_max, max_conducted, max_EIRP − antenna_gain_dBi + feed_loss_dB )
```

| Term | Source |
|---|---|
| `requested` | `tx_power_dbm` in `node.toml` (absent → term ignored) |
| `card_max` | highest TX power the driver allows on that channel (nl80211; already capped by the loaded regdb) |
| `max_conducted` | profile: `bands.<band>.maxConductedDbm` (`null` → term ignored; set only in `fcc`, §6.1) |
| `max_EIRP` | profile: `bands.mesh24.maxEirpDbm` or `bands.mesh5.maxEirpDbm` |
| `antenna_gain_dBi`, `feed_loss_dB` | `node.toml`, per band (defaults 5 dBi / 0 dB; feed loss ≤ 3 dB) |

- EIRP limits apply to the **total of all TX chains**. The TX power configured via nl80211 is the **total across
  chains** (mt76 subtracts the per-path delta itself), so `skein-radiod` sets `tx_total` directly (ADR-063; V-REG-10
  closed).
- TX beamforming is off on mesh interfaces (ADR-037), so no beamforming gain is added.
- Arithmetic is exact in hundredths of a dB, the kernel's mBm/mBi: a value with at most two decimals is taken as
  written, a finer one is rounded towards less TX power (gain up; loss, request and limits down) (ADR-080).
- The result is rounded down to a whole dBm: mac80211 sets only whole, non-negative dBm, so the driver's power step is
  1 dB (ADR-080). If the formula without `card_max` gives less than 0 dBm (a negative request, or an antenna gain above
  `max_EIRP` + counted feed loss), the band stays down (A16, §4).
- `skein-radiod` publishes per band: `tx_total`, the estimated EIRP (`tx_total + gain − loss`, with the counted loss)
  and which term limited it (dashboard, `/metrics`). On ties the regulatory term is reported first: `max_EIRP`,
  `max_conducted`, `card_max`, `requested` (ADR-080).
- The validator computes everything except `card_max` when it reads the configuration; `skein-radiod` adds the
  channel's maximum from nl80211 (ADR-080).

**Worked example** — `etsi`, `mesh24` on the AW7916 (2.4 GHz 2T2R), default antenna values (5 dBi, 0 dB feed loss),
no request:

| Step | Value |
|---|---|
| `max_EIRP − gain + loss` | 20 − 5 + 0 = **15 dBm** |
| `tx_total` | min(card_max, 15) = 15 dBm if the card allows ≥ 15 dBm |
| EIRP check | 15 + 5 − 0 = 20 dBm = 100 mW ✓ |
| Per chain (informative; mt76 derives it from the total) | 2 TX chains: 15 − 10·log10(2) ≈ **12 dBm** per chain |

Same antenna on `mesh5`: 27 − 5 + 0 = 22 dBm total (informative: 5 GHz TX on AW7916 ports 1–2 → 19 dBm per chain).
A higher-gain antenna never raises EIRP; it lowers TX power and improves reception. An operator entry of 5 dB feed
loss is capped to 3 dB: `mesh24` → 20 − 5 + 3 = 18 dBm.

## 3. Profile `etsi` — EU, Italy as reference (only profile in v1)

### 3.1 Common settings

| Item | Value |
|---|---|
| Regdomain | `IT` only in v1; other EU country codes later |
| Regdb | stock upstream `wireless-regdb` (§5.1, ADR-060) |
| Encryption | SAE with CCMP-128, PMF required (`ieee80211w=2`), shared mesh passphrase; always on in v1 |
| Gossip | HMAC on (ADR-046) |
| Callsign ID | off |
| Gateway | allowed (ADR-043) |
| 5150–5350 MHz, 5725–5875 MHz | not used (§3.3) |
| 6 GHz | not used (shares the 5 GHz radio; VLP rules unsuitable) |
| UNII-4 | not applicable (US band) |

### 3.2 Bands and mountings

| Interface | Mounting | Channels (40 MHz) | MHz | Max EIRP | DFS | Conditions |
|---|---|---|---|---|---|---|
| `mesh24` | `ground`, `uas` | 1+5 | 2402–2442 | 20 dBm (100 mW) | no | adaptivity per EN 300 328 via the card's CSMA/CA; vendor EN 300 328 v2.2.2 reports requested (V-HW-11) |
| `mesh5` | `ground` | one pair per mesh from 100+104, 108+112, 132+136, chosen by hash of the mesh ID | 5490–5530 / 5530–5570 / 5650–5690 | 27 dBm (500 mW, no TPC) | yes, CAC 60 s | every node is a DFS master (§3.4); weather-radar pairs excluded (A-REG-3) |
| `mesh5` | `uas` | — | — | — | — | off: use for UAS not permitted in 5470–5725 MHz |

Consequences:
- All `ground` nodes of a mesh form **one 5 GHz mesh** on the same pair; `uas` nodes join over `mesh24`, which is also
  batman's primary hard interface (ADR-038).
- `mesh5` is unavailable for ≥ 60 s after every boot (CAC); `mesh24` carries the mesh meanwhile. Boot-time targets
  refer to `mesh24` (T10, HW-M4).
- Radar events on moving nodes may cause channel moves (CEPT: DFS may be unreliable in motion) → risk N2.
- DFS master duties and the mesh-DFS wpa_supplicant patches (ADR-063, V-NET-9) are needed on **all** `ground` nodes in
  v1.
- No range target: ranges are measured and published per band and antenna (ADR-052).

### 3.3 Legal basis per band

Source: Commission Implementing Decision (EU) 2022/179 as amended by (EU) 2022/2307, Annex Tables 1–3
(<https://eur-lex.europa.eu/eli/dec_impl/2022/2307/oj/eng>); harmonised standards EN 300 328, EN 301 893, EN 300 440.

| Band (MHz) | Rule | Conditions (decision text) | Skein use |
|---|---|---|---|
| 2400–2483.5 | EN 300 328 | 100 mW EIRP; adaptivity required | `mesh24`, all nodes incl. `uas` |
| 5150–5250 | EU 2022/179 as amended | — | not used |
| 5250–5350 | EU 2022/179 as amended | indoor only | not used |
| 5470–5725 | EU 2022/179 as amended; EN 301 893 | indoor and outdoor; 1 W EIRP, 500 mW without TPC; installations in road vehicles only as slave under a fixed master, ≤ 200 mW; "use for UAS ... not permitted"; DFS: "the DFS mechanism shall ensure that the probability of selecting a given channel is the same for all available channels ... near-uniform spread of the loading" | `mesh5`, `ground` nodes, 27 dBm EIRP; not `uas` |
| 5725–5875 | EN 300 440 (SRD) | 25 mW | not used |
| 5925–6425 | — | — | not used |

- **TPC**: Linux/mt76 offers no TPC, so the 500 mW (27 dBm) value applies.
- **Uniform channel selection**: each mesh picks its pair uniformly from `allowedPairs` via the hash of its mesh ID, so
  different meshes spread near-uniformly over the pairs. Assumed to satisfy the rule (A-REG-2), with the weather-radar
  pairs excluded (A-REG-3).
- **Road vehicles**: a portable `ground` node (a DFS master) inside a moving road vehicle is assumed not to be an
  "installation in road vehicles" (which in 5470–5725 MHz is only allowed as a slave under a fixed master, ≤ 200 mW):
  A-REG-1, risk N12 accepted.

### 3.4 DFS behaviour (all `ground` nodes)

- **Every `ground` node is a DFS master** (EN 301 893: ad-hoc/mesh operation = master). mt76 implements radar
  detection for MT7915/MT7916 in mainline. DFS in 802.11s mesh needs OpenWrt's hostapd patches 010 (mesh: allow DFS
  channels), 011 (mesh: deterministic channel on channel switch) and 012 (nl80211: set HANDLE_DFS for mesh channel
  switch), packaged in Nix; without them a radar hit can split the mesh (ADR-063; verify on WPR, V-NET-9).
- **Hashed pair sequence**: every node derives the same order of `allowedPairs` from a hash of the mesh ID; the first
  entry is the operating pair, the following entries are the move targets. Each mesh starts on any allowed pair with
  equal probability. Algorithm `chan-seq-v1` (ADR-060, frozen; exact specification ADR-078):
  ```text
  seed  = SHA-256(b"skein-chan-v1" ‖ UTF-8 mesh ID "skein-<name>")
  words = ChaCha20 keystream (RFC 8439; key = seed, nonce = 12 zero bytes, counter from 0), little-endian u32 words
  pairs = allowedPairs sorted by primary channel (canonical order: 100+104, 108+112, 132+136)
  for i = n−1 down to 1: b = i+1; draw words until x < 2^32 − (2^32 mod b); j = x mod b; swap pairs[i], pairs[j]
  ```
  Reference: `skein-alpha` → 100+104, 132+136, 108+112 (more vectors in ADR-078). Implemented in `skein-config`
  (`chan_seq`) and, independently, in `tools/chan-seq-reference`, which generates the golden vectors.
- **CAC 60 s** on the target pair before `mesh5` transmits: at boot, after a mounting change to `ground`, after a mesh
  name change, and before using the next pair. wpa_supplicant mesh does a normal CAC (no background/zero-wait DFS for
  mesh). `mesh24` runs normally during CAC.
- **In-service monitoring** while operating. On radar the node vacates the pair within 10 s; the pair stays
  unavailable for the 30-min non-occupancy period (enforced by cfg80211).
- **Radar move**: the mesh moves to the next pair of the same hashed sequence, so nodes converge instead of scattering
  (T24). The detecting node sends a mesh channel-switch announcement if supported (V-NET-9) and immediately a gossip
  `RadarEvent {pair, next_pair}` over `mesh24`; every node receiving it moves to `next_pair` (CAC 60 s). Safety net: a
  node with no `mesh5` peers for 30 s while gossip shows its neighbours on another pair follows that pair (ADR-060).
- **No pair available**: `mesh5` goes down, `mesh24` keeps the mesh, dashboard alarm.
- **Return**: back to the first pair of the sequence after its non-occupancy period ends (CAC again).
- **Weather-radar pairs** 116+120 and 124+128 (5600–5650 MHz, 10-min CAC) are never used (A-REG-3, assertion A3).
- CEPT notes that DFS may be unreliable in motion; radar events on moving nodes may cause channel moves (risk N2).

### 3.5 Italy

- Private RLAN use is free use (no individual authorisation) (verify).
- Transposition of EU 2022/179 as amended by 2022/2307 into the PNRF: assumed to match (A-REG-4).
- A portable DFS master inside a moving road vehicle is not an "installation in road vehicles" (A-REG-1).
- MIMIT is not consulted (owner decision, ADR-068).

### 3.6 Recorded assumptions (ADR-068)

The owner decided not to consult MIMIT and to assume compliance. These are recorded assumptions, not verified facts;
the operator carries the residual risk (§3.7, N9).

| ID | Assumption | Replaces | Consequence |
|---|---|---|---|
| A-REG-1 | A portable DFS-master `ground` node carried inside a moving road vehicle is not an "installation in road vehicles" → allowed as `ground` | V-REG-15 | N12 accepted (rating kept) |
| A-REG-2 | Hash-per-mesh uniform selection over 100+104 / 108+112 / 132+136 satisfies the EU uniform-probability / near-uniform-loading DFS rule | V-REG-14 (selection part) | `chan-seq-v1` as specified (§3.4) |
| A-REG-3 | The weather-radar pairs 116+120 / 124+128 may be excluded | V-REG-14 (weather-radar part) | `allowedPairs` final; assertion A3 |
| A-REG-4 | Italy's transposition (PNRF) matches EU 2022/179 as amended by 2022/2307 | V-REG-11 | §3.3 applies in Italy as written |

### 3.7 Conformity and card certification

- **EU RED**: there is no "modular approval" in the EU. Whoever puts the final equipment into service is responsible
  for its conformity (self-declaration under Annex II is possible). Skein keeps conformity assessment **out of scope
  permanently** (ADR-033, reaffirmed by ADR-068); operators remain responsible (risk N9).
- **AW7916 certification finding** (ADR-061): the AsiaRF AW7916-NPD/AED FCC grant (FCC ID TKZAW7916-NPD; AED added
  2024-12-25) covers only 2412–2462, 5180–5240, 5745–5825 and 5845–5885 MHz (+6 GHz indoor client) — **no 5250–5725
  MHz**, i.e. no certified DFS operation. There is no public EU DoC, EN 301 893 or EN 300 328 v2.2.2 report. Max
  certified antenna gain: 5 dBi (dipole). The v1 `mesh5` band is therefore not covered by any known AW7916 certificate
  (risk N13).
- **Alternatives** with DFS bands in their FCC grants: AsiaRF AW7990-AED (TKZAW7990-AED: 5260–5320 and 5500–5720 MHz
  with DFS reports) and Compex WLE7002E25 (TK4WLE7002E25 with a "Master DFS" test report) (`06-hardware.md` §1.1).
- **Decision at WPR.1**: AsiaRF (AW7916, AW7990) and Compex (WLE7002E25) are asked for the signed EU DoC + EN 301 893
  (master DFS) + EN 300 328 v2.2.2 reports (V-HW-11, which absorbs V-REG-8 and V-REG-13); AW7916 and AW7990 are
  benched in WPR. The profile values do not depend on the card; antenna gain limits follow the chosen card's documents.

## 4. Assertions

Build = Nix assertion on the profile data (and, for A6 and A16, on the per-band defaults set in Nix); Runtime =
`skein-radiod` validation of what Nix cannot see: node settings (`node.toml`), the loaded regdb and driver read-back.
Profile data is checked **only at build time**: every profile shipped in the image is checked (`node.toml` selects
the profile at runtime), and the runtime trusts `/etc/skein/profiles.json`, parsing it strictly but not re-checking it
(ADR-076). The build checks are implemented in `nix/lib/regulatory.nix` (ADR-072). Tests T8 and T28 cover both sides.

Conventions (ADR-072): 2.4 GHz channel n is centred at 2407 + 5n MHz, 5 GHz channel n at 5000 + 5n MHz; a 40 MHz pair
is `[n, n + 4]` (primary below secondary) with `n` on the 802.11 40 MHz raster (36 + 8k up to 140, 149 + 8k up to 173)
and spans its two 20 MHz channels; "touching" or "overlapping" a range means sharing more than an edge.

Structure (every profile): the profile type (`nix/lib/profile-types.nix`) admits only `widthMHz = 40` on both bands,
`channelSelection = "hash(meshId)"` on `mesh5`, and as `allowedPairs` only a non-empty list of 40 MHz pairs without
duplicates (a duplicate doubles that pair's chance of coming first and breaks the uniform selection, A-REG-2), written
in one definition: definitions that Nix merges could repeat a pair that none of them repeats (ADR-085 item 4). These
are the rules `skein-profiles`' parser applies, so a profile Nix accepts also parses on the node. The checks below add
the policy and do not repeat the structure (ADR-118, ADR-123).

| # | Check | Build | Runtime |
|---|---|---|---|
| A1 | `mounting` is set (`ground` \| `uas`); unset → §5.4 | — | ✓ |
| A2 | `etsi` `mesh5`: every `allowedPairs` entry inside 5470–5725 MHz; `dfs = true`, `cacS ≥ 60`, `maxEirpDbm` set and `≤ 27` (the structure of `allowedPairs`, the width and the selection rule are the profile type's, above) | ✓ | — |
| A3 | `etsi` `mesh5`: no pair overlapping 5600–5650 MHz (weather radar: 116+120, 124+128; A-REG-3); 132+136 only shares the 5650 MHz edge and is allowed | ✓ | — |
| A4 | `mounting = "uas"` ⇒ `mesh5` disabled (not started). Build: the `etsi` data has `mountings.uas.mesh5 = false` (ADR-072); runtime: the node's mounting | ✓ | ✓ |
| A5 | `mesh24`: the HE40 pair `channel` + `channel + 4` inside 2400–2483.5 MHz (all profiles; the width is the profile type's, above); `etsi`: `maxEirpDbm` set and `≤ 20` | ✓ | — |
| A6 | Per band: `antenna_gain_dbi ≥ 0` (default 5 dBi); `feed_loss_db ≥ 0` (default 0); values above 3 dB are accepted and clamped to 3 dB (ADR-060). Build: the per-band defaults set in Nix (ADR-072); runtime: the values from `node.toml` | ✓ | ✓ |
| A7 | `dfs = false` ⇒ channel outside the DFS ranges of the regdomain. Build: ranges from a table verified against the pinned wireless-regdb (IT: 5250–5350, 5470–5725 MHz); a regdomain without data fails (ADR-072); at runtime A11 checks the loaded regdb | ✓ | — |
| A8 | No channel reaching 6 GHz (from 5925 MHz; all profiles); `etsi`: no channel in 5150–5350 or 5725–5875 MHz | ✓ | — |
| A9 | `etsi`: `crypto = true` (always on in v1) | ✓ | — |
| A10 | `etsi`: `regdomain = "IT"` (v1) | ✓ | — |
| A11 | Channel and width permitted by the loaded regdb (ceiling); every regdb rule covering a band allows at least the band's `maxEirpMw` as the regdb encodes it, ⌊100 · 10·log10(mW)⌋ mBm, read exactly through nl80211 (`etsi`: `mesh24` 2000 mBm, `mesh5` 2698 mBm; ADR-083) | — | ✓ |
| A12 | Read-back from the driver: channel, width and `tx_total` as computed (§2.3); estimated EIRP ≤ `max_EIRP`; `tx_total ≤ maxConductedDbm` when set | — | ✓ |
| A13 (L5) | `regdb = "skein-ham"` ⇒ `crypto = false` and `callsignId = true` | ✓ | — |
| A14 (L5) | `callsignId` ⇒ node callsign configured | — | ✓ |
| A15 (L5) | `fcc` ⇒ `regdb = "upstream"` (stock US regdb) | ✓ | — |
| A16 | Per band: the TX power formula without `card_max` (§2.3) is ≥ 0 dBm, the lowest power mac80211 sets; fails for a negative `tx_power_dbm` or an antenna gain above `max_EIRP` + counted feed loss (ADR-080). Build: `maxConductedDbm` ≥ 0 when set, and the per-band defaults set in Nix against every shipped profile; runtime: the values from `node.toml` | ✓ | ✓ |
| A17 | Per band: `maxEirpMw` and `maxEirpDbm` are both `null` or both set, and 10·log10(`maxEirpMw`) rounds to `maxEirpDbm` (ADR-083; from S3.05) | ✓ | — |
| A18 | Per band: `mesh.distanceM` ≤ 114 750 m, the longest distance whose coverage class, `(d + 449) / 450` as `iw phy set distance` computes it, fits 255 (ADR-210; from S3.02) | ✓ | — |

## 5. Implementation

### 5.1 Regulatory databases

| Variant | Content | Phase |
|---|---|---|
| `upstream` | stock wireless-regdb; its IT entry allows 2400–2483.5 MHz at 20 dBm and 5470–5725 MHz at 27 dBm (500 mW) with DFS and without NO-OUTDOOR — everything v1 uses (ADR-060) | v1 (`etsi`), L5 (`fcc`) |
| `skein-ham` | custom signed: upstream + US 5855–5895 MHz amateur range for `ham-us`; runtime regdb switching (V-REG-4) needed only then | L5 |
| ~~`skein-ism`~~ | dropped in Rev 2.1 (its only purpose was outdoor 5150–5250 MHz, no longer used) | — |

- Built in Nix; Skein variants are signed with a Skein project key; the kernel is built with
  `CONFIG_CFG80211_REQUIRE_SIGNED_REGDB` and the key in `CONFIG_CFG80211_EXTRA_REGDB_KEYDIR`.
- The loaded IT entry must permit 5470–5725 MHz with DFS for all `allowedPairs` at ≥ 500 mW EIRP and 2400–2483.5 MHz at
  ≥ 100 mW, compared as the regdb encodes them: the stock entry stores 2698 mBm (26.98 dBm) and 2000 mBm (A11 checks this
  at runtime, ADR-083). The kernel applies the rule to TX power in whole dBm (26 and 20 dBm).
- Selection: kernel parameter `firmware_class.path=/run/skein/firmware`; `skein-radiod` places the selected
  `regulatory.db` there and runs `iw reg reload` before setting the country (verify mechanism, V-REG-4). v1 ships one
  variant; switching variants at runtime matters from L5 on.

### 5.2 How `skein-radiod` applies a profile

1. Load `node.toml` (merged over the Nix defaults), the mesh passphrase (`/persist/skein/mesh-passphrase`) and the
   shipped profiles (`/etc/skein/profiles.json`, written by Nix); run the runtime checks (§4) (ADR-076).
2. Ensure the regdb variant is loaded; set the country (`IT`); confirm the active regdomain via nl80211.
3. Resolve the mounting: unset or `uas` → `mesh5` not started; `ground` → derive the `mesh5` pair sequence from the
   mesh ID and take the first pair not in non-occupancy (§3.4).
4. Compute `tx_total` per band (§2.3; `card_max` comes from the wiphy, before any interface exists) and set it via
   nl80211, on the path the card's quirk module chooses, before the band starts; again after every interface creation
   and driver reload (ADR-193).
5. Generate the wpa_supplicant mesh configuration per interface (frequency, HE40, SAE/PMF, link settings) and start
   it; `mesh5` joins only after CAC (§3.4).
6. After the join, read back channel, width and TX power (A12).
7. Publish profile, mounting, channels, `tx_total`, estimated EIRP, limiting term and CAC/radar state incl. the current
   position in the pair sequence (dashboard, `/metrics`, gossip).

The reconcile loop re-applies after drift (e.g. driver reload after a firmware crash, watchdog recovery). radiod
observes and plans again on kernel and wpa_supplicant events, on a change of the desired state, after its own actions
and at its deadlines; observes everything again after a lost event (a netlink overrun, a lost connection or control
socket, a driver reload); and observes everything every 60 s, T27's radio recovery limit (ADR-183).

### 5.3 Changing the mounting

1. Dashboard → mounting → **confirmation dialog** listing: for `ground`, the mesh's 5 GHz DFS pair, max EIRP 27 dBm
   and the computed TX power, 60 s CAC before `mesh5` joins, and that use in a road vehicle is as a portable node in the
   cabin only (A-REG-1); for `uas`, that `mesh5` is switched off and the node uses `mesh24` only; the antenna gain and
   feed loss per band (confirm or edit).
2. The operator confirms explicitly → `skein-radiod` persists `node.toml`, tears down or creates `mesh5` only (`mesh24`
   keeps running; its TX power is re-applied only if its antenna values changed); gossip re-announces.

Profile change (L5 only; v1 has one profile): same dialog plus the profile consequences (crypto, callsign ID, regdb,
channels); `skein-radiod` tears down both mesh interfaces, loads the regdb, applies the country and recreates them.

### 5.4 Mismatch and failure handling

| Situation | Behaviour |
|---|---|
| Band disabled in the image (`skein.settings.radio.<band>.enabled = false`) | that band is never started (ADR-077) |
| Node ID, mesh name or passphrase missing (first boot, after factory reset) | both bands down; the dashboard (over the EUD port) asks for them and suggests a node ID (ADR-076, ADR-079) |
| `node.toml` unreadable (syntax error, unknown key, wrong type or value) | both bands down; error on the dashboard; no fallback to the Nix defaults (ADR-076) |
| `mounting` unset (e.g. after provisioning) | `mesh24` runs; `mesh5` not started; dashboard banner until the mounting is set |
| `mounting = "uas"` | `mesh5` off by design; the node peers on `mesh24` only |
| A runtime check fails for one band | only that band goes down (not started or torn down); reason on the dashboard and in status; the other band is not affected |
| Loaded regdb rejects channel or power (A11) | as above; usually wrong regdb variant or country (V-REG-4) |
| Driver read-back differs (A12) | as above |
| A band's interface unread (its link not read yet, or its reading failed) | no interface created, nor IPv6 off, TX power, start or `mesh_nolearn` on it, until it is read; stops and the card's regdomain and coverage class still apply; a running band whose TX power must go below the level radiod knows to be in force is stopped (a TX power set that did not report done counts at its level, or at the level read back before it where that is higher, as it may have applied or not), and so is a band whose unit may run and whose level in force radiod cannot know (adopted while its shell keeps bounds, with none for the band's interface or none readable, or an estimated level whose set did not report done); each starts again at the new level once read (owner decisions of 2027-01-01; ADR-217, ADR-225, ADR-226, ADR-227) |
| CAC in progress | `mesh5` not yet joined; `mesh24` carries traffic; CAC state on the dashboard |
| Radar on the current pair | move to the next pair of the hashed sequence (§3.4) |
| No pair available | `mesh5` down, `mesh24` keeps the mesh, dashboard alarm; return to the first pair after non-occupancy |
| Profile mismatch between nodes (gossip) | dashboard warning; nodes do not form a common mesh |
| Mounting misdeclared by the operator | not detectable; mitigations: confirmation dialog, mounting in dashboard header and node table, pre-deployment checklist (N9, R17) |

## 6. Appendix — later profiles (L5)

Kept as reference only; not built in v1. Values set by ADR-068.

### 6.1 `fcc` — United States, unlicensed

| Item | `mesh24` | `mesh5` |
|---|---|---|
| Channels | 1+5 (HE40) | 149+153 (UNII-3, 5735–5775 MHz) |
| Mountings | `ground`, `uas` | any, incl. `uas` |
| Power | 30 dBm conducted / 36 dBm EIRP | 30 dBm conducted / 36 dBm EIRP |
| Profile fields | `maxConductedDbm = 30`, `maxEirpDbm = 36`, `maxEirpMw = 4000` | `maxConductedDbm = 30`, `maxEirpDbm = 36`, `maxEirpMw = 4000` |
| DFS | no | no |
| Crypto | SAE | SAE |
| Regdb | stock US (`upstream`) | stock US (`upstream`) |

Notes:
- Profile-wide: `crypto = true`, `gatewayAllowed = true`.
- TX power: `tx = min(request, card_max, maxConductedDbm, maxEirpDbm − antenna_gain + feed_loss)` (§2.3).
- 6 dBi rule: above 6 dBi antenna gain the conducted power is reduced 1 dB per dB; the EIRP term produces this
  (36 − gain < 30 dBm for gain > 6 dBi).
- A custom regdb on certified hardware is a Part 15 risk → `fcc` uses the stock US regdb.
- Mesh nodes are DFS masters; using US DFS channels would need master-grade DFS → `fcc` stays on UNII-3 (no DFS), which
  allows any mounting incl. `uas`.

### 6.2 `ham-us` — United States, amateur (Part 97)

| Item | `mesh24` | `mesh5` |
|---|---|---|
| Rules | ISM (as `fcc`) | amateur 5 cm: 173+177 = 5855–5895 MHz |
| Channels | 1+5 (HE40, as `fcc`) | 173+177 |
| Regdb | `skein-ham` | `skein-ham` (+ possible mt76 channel patch) |
| Power | as `fcc` (30 dBm conducted / 36 dBm EIRP) | card max (Part 97: minimum power necessary; no EIRP rule) |
| DFS | no | kept as a courtesy |
| Mountings | no mounting rules | no mounting rules; `uas` allowed (verify Part 97 airborne operation, V-REG-16) |
| Crypto | **none** (whole mesh; payload crosses ham links) | **none** |

- `mesh5` sets neither `maxEirpDbm`/`maxEirpMw` nor `maxConductedDbm`, so the formula reduces to min(requested, card_max); the
  operator keeps power to the minimum necessary (`tx_power_dbm`).
- Callsign ID in clear every ≤ 10 min and in every gossip packet (envelope `callsign` field); gossip HMAC disabled.
- `hamTrafficWarning = true`: encrypted user traffic → warning only, never blocked.
- `gatewayAllowed = true`, with the encrypted-traffic warning.
- Operator licence: the project owner holds an Italian (CEPT) licence. CEPT reciprocity in the US: operator must not
  be a US citizen, short visits only, station ID `W#/<call>` (`#` = call area), carry licence + passport. To verify
  (V-REG-9). The ID string supports a prefix (`id_format` setting, L5).

### 6.3 `ham-it` — dropped permanently

- Italian 5 GHz amateur allocations are fragmented: 5650–5670 MHz (status unclear), 5760–5770 MHz, 5830–5850 MHz →
  no 40 MHz channel.
- Italian rules would require the callsign in every packet, and unattended relays need an authorisation.
- V-REG-3 is closed.

## 7. Open regulatory items

| ID | Item | Blocks |
|---|---|---|
| V-HW-11 | Vendor EU DoC + EN 301 893 (master DFS) + EN 300 328 v2.2.2 reports for AW7916, AW7990 and WLE7002E25, incl. antenna gain limits (absorbs V-REG-8, V-REG-13; defined in `10-risks-open-items.md`) | card decision at WPR.1; antenna choice for OTA and field use |
| V-REG-4 (L5) | Loading/switching a signed `regulatory.db` at runtime via firmware path + `iw reg reload` | variant switching (`skein-ham`, L5) |
| V-REG-9 (L5) | CEPT reciprocity in the US for the owner's Italian licence: eligibility, privileges (5 cm), ID format | `ham-us` |

Recorded assumptions instead of open items: A-REG-1..4 (§3.6).

Related: V-NET-9 (mesh-DFS wpa_supplicant patches 010/011/012/464 identified, verify on WPR; mesh channel-switch
announcements, hashed sequence in mesh; `10-risks-open-items.md`).

V-REG-16 (L5): `ham-us` `uas` (airborne) operation under Part 97.

Closed in Revision 2: V-REG-1, V-REG-2, V-REG-5, V-REG-6, V-REG-7 (HaLow removed), V-REG-3 (`ham-it` dropped).
Closed in Rev 2.1: V-REG-12 (SRD 5725–5875 MHz not used). V-REG-11 reworded (the tripod classification part is
replaced by V-REG-15).
Closed in Rev 2.2: V-REG-10 (TX power is the total across chains, ADR-063); V-REG-11 → A-REG-4, V-REG-14 → A-REG-2 +
A-REG-3, V-REG-15 → A-REG-1 (ADR-068); V-REG-8 and V-REG-13 merged into V-HW-11 (ADR-061); L5 appendix values set
(ADR-068).
