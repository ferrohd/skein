# ADR-113 Airtime by batman-adv's packets: data frames decrypted with their transmitter's keys, the control share and the floods beside it **[Amended by ADR-134: item 3, `fragment` and `multicast-copy`; ADR-165: item 2, a missing key read again at once; ADR-172: item 3, gossip's envelope in categories of its own]**

- **Status:** Accepted
- **Date:** 2026-12-23
- **Amends / supersedes:** ADR-112 items 2 (records of version 2, a frame's first 512 bytes), 5 and 6 (the data
  frames' categories, `channel.csv`'s columns); 08 §2.6, §4 and T11 (floods measured beside the control share); 12
  §5 (S2.12b)
- **Issue / PR:** #286 (S2.12b)

## Decision
Owner decisions while planning S2.12b; every option chosen was the recommended one.
1. **A data frame counts by what it carries,** read from its first bytes:
   - **its 802.11 header:** receiver, transmitter, TID, A-MSDU and Mesh Control Present (9.2.4, 9.3.2.1);
   - **its plaintext:** the Mesh Control field (9.2.4.7.3), LLC/SNAP and the EtherType, batman-adv's packet
     (`batadv_packet.h`), and the Ethernet frame inside, as far as the gossip's UDP port. An A-MSDU counts by its
     first subframe.
2. **A protected frame is decrypted with its transmitter's keys,** from mac80211's debugfs on simhost:
   `ieee80211/<wiphy>/keys/<n>/` (`algorithm`, `keyidx`, `key`, and a `station` link for a station's key).
   - **The key:** for a frame to one station, the transmitter's key of that station with the frame's Key ID (the
     pairwise key); for a frame to a group, its key of no station with that ID (the radio's own group key).
   - **No `conf_flags`:** simhost's kernel (7.3) has no file marking pairwise keys. Keys sharing a station and an ID
     are each tried, and the plaintext check picks one.
   - **When keys are read:** the first time a radio's frame needs them, and again when none of its keys opens a
     frame, at most every 100 ms. Keys change only when a peering is made, and its keys exist before its first
     frame.
   - **Counter mode only** (12.5.3): the nonce is the priority (the TID), A2 and the PN, and counting starts at 1.
     The MIC is not checked, because a record has only the frame's first bytes.
   - **The plaintext check:** Mesh Control and LLC/SNAP, 48 known bits. A frame that fails it with every key, has no
     key, or whose transmitter is no node's radio counts as `undecrypted`, and its problem is logged.
   - **The crates:** `aes` 0.9 and `ctr` 0.10 from RustCrypto, vetted below (ADR-081 item 4: cryptography). They
     use `cipher` 0.5, which the workspace already has through `chacha20`, and add 3 crates to `Cargo.lock`
     (`aes`, `ctr`, `cpubits`).
   - **Keys stay inside skein-sim:** they never reach logs. Their type has a redacted `Debug` and no `Display` or
     `Serialize`.
3. **The data frames' categories,** in place of `group-data` and `unicast-data`:

   | Category | Frames | Share |
   |---|---|---|
   | `elp` / `elp-probe` | batman-adv's ELP to a group / to one neighbour (a probe, padded to 200 B) | control |
   | `ogm` | OGM2 (and B.A.T.M.A.N. IV's OGM) | control |
   | `gossip` | IPv4 UDP to 239.73.0.1:7373 (04 §9, §14), in any batman-adv packet | control |
   | `flood` | a batman-adv broadcast packet, each of its sends | flood |
   | `multicast` | the multicast packet type, or a unicast packet carrying a frame to a group (a unicast copy) | |
   | `data` | a unicast packet to one station, and fragments | |
   | `batman-other` | ICMP, unicast TVLVs (translation tables, roaming), DAT's 4-address packets, network coding | |
   | `non-batman` | another EtherType, such as IPv6 sent on a mesh interface itself | |
   | `undecrypted` | a protected data frame no key opens | |

   `beacon` and `peering` are control too. Gossip counts as `gossip` in any envelope.
4. **`channel.csv`'s shares:**
   - `control_us` and `control_pct` are REQ-NET-06's control traffic: beacons and peering, ELP and its probes,
     OGMs, gossip;
   - `flood_us` and `flood_pct` are batman-adv's floods, beside the control share.

   T11 measures floods and reports them beside the share. Its row in 08 §3 is amended to say so.
5. **Records of version 2:** version 1's fields, with a frame's first 512 bytes instead of 256.
   - At 50 nodes, gossip's first hop lists 49 destinations; its UDP port is then 358 bytes into the plaintext, past
     the 40 bytes of the header and CCMP header.
   - Patch 0006 sends version 2. It is offered to the fork once this merges (ADR-087), stacked on the HT/VHT patch
     (fork PR #23), whose code it uses.
6. **The VM test `sim-airtime` covers every kind:**
   - the timers' kinds, exactly;
   - floods (`ping -b`);
   - stand-ins for gossip and multicast (an `autojoin` address, bash's `/dev/udp`);
   - data (a `probe` flow).

## Why
- **The transmitter's debugfs:** simhost has every radio's keys, readable by root, with no change to wpa_supplicant
  or the kernel. The keys stay in skein-sim's memory.
- **No MIC:** checking it needs the whole frame, but records carry 512 bytes. A wrong key passes the 48-bit check
  once in 2⁴⁸ tries.
- **Read again on a miss:** a new peering is the only change. Rate-limiting the re-reads to 100 ms keeps the cost of
  a radio without keys small.
- **Multicast by the inner destination:** the 3× cost is the flood's whatever it carries, while unicast copies and
  the multicast packet type both deliver to a group. Gossip is control traffic in any envelope.
- **Control without floods:** REQ-NET-06 lists control traffic without floods, and 04 §12 compares its budget with
  "Total without floods". Both columns let S2.13 assert either.
- **`aes` and `ctr` (ADR-081 item 2):**
  - **Fit:** counter mode is exactly CCM's encryption. `Ctr128BE` counts the whole block, which equals CCM's 2-byte
    counter below 65 536 blocks; a frame takes at most 144.
  - **Tests:** the crates are tried against the standard's test vector, the independent reference's frames and the
    recorded frames.
  - **Health:** both are from RustCrypto and widely used. `cargo-deny` passes. Their types stay inside `ccmp`.
  - **Cost:** less than an own AES. `ccm` alone would need the whole frame for its MIC.
- **512 bytes:** with 256, gossip to more than about 25 destinations would count as `multicast`. A record now
  carries 48 + 8 per attempt + up to 512 bytes.

## Rejected alternatives
- **Capturing on each node's mesh interfaces** (plaintext Ethernet frames): there is no way to tie a capture to its
  record, because Ethernet frames carry no 802.11 sequence number or rate.
- **Keys from wpa_supplicant's debug output** (`-K`): the keys would reach logs.
- **Checking the MIC:** records of up to 2.3 KB.
- **Multicast by batman-adv's envelope alone**, where unicast copies count as data; **floods in the control
  share**, as T11's list read alone; **the control share without flood columns**.
- **Keeping 256 bytes**, or sending the whole frame.
- **An own AES:** a crate does the job (ADR-081 item 1).

## Findings (the probe run of `sim-airtime`, 2026-12-23: nodes 1 and 4, both bands, `hwsim0` captured)
- **Decryption:** the MIC of all 3250 protected data frames checked with their transmitter's key, using nonce TID
  (all 0), A2 and PN. Group frames use Key ID 1, the radio's own group key; unicast frames Key ID 0, the pairwise
  key.
- **batman-adv 2026.4's multicast:** gossip and small multicast went as the multicast packet type to one
  destination, and 1300-byte datagrams as unicast copies. 04 §8 puts unicast copies first; #289 takes that up.
- **Floods:** each broadcast ping was sent 3 times on each band by its originator, and not again by the other node,
  whose one neighbour is the originator (`DUPORIG`).
- **No IGMP/MLD querier runs in the simulator** (04 §8 has one per node, S3): every node announces "want all"
  multicast, so multicast reaches nodes before they join.
- **IPv6 on the mesh interfaces themselves:** MLD reports to ff02::16, 40 frames in 2 minutes, counted as
  `non-batman`.
- **No A-MSDU** was seen.

## Consequences
- **Code:** in `testbed::airtime`:
  - `ccmp` (counter mode, the CCMP header, keys);
  - `keys` (`InstalledKeys`, `DebugfsKeys`, `KeyRing`);
  - `payload` (the layered parser, the categories);
  - `frame::Share` and `frame::Kind`;
  - `Channel`'s control and flood time;
  - records of version 2;
  - `ThreadedAirtime` takes the keys port.
- **Tools:** `tools/ccmp-reference` (Python `cryptography`, AES-CCM), checked against the standard's vector, and
  its fixture `ccmp-v1.json`.
- **Tests:**
  - unit tests: the standard's vector, the reference's frames, 17 recorded frames with their radios' keys, packets
    built byte by byte, the debugfs reader and the key ring;
  - VM tests: `sim-airtime` checks every kind and the shares, and `wmediumd` checks records of version 2.
- **wmediumd:** patch 0006 sends version 2.
- **Docs:** 08 §2.6, §4 and T11; 12 §5 (S2.12b); ADR-112 is marked.
