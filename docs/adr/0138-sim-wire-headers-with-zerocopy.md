# ADR-138 Ethernet, 802.1Q, IPv4 and UDP headers in skein-sim: own structs cast by zerocopy, pinned to the kernel's uapi layout; no packet-parsing crate

- **Status:** Accepted
- **Date:** 2026-12-25
- **Amends / supersedes:** — (adds zerocopy to the workspace's dependencies, 07 §6.2)
- **Issue / PR:** #390

## Decision
Owner decisions while planning #390, after vetting the packet-parsing crates (ADR-081).
1. **One module, skein-sim's `testbed/wire.rs`,** holds the Ethernet, 802.1Q, IPv4 and UDP headers skein-sim reads
   and writes: `#[repr(C)]` structs of bytes and network-order fields (`Ethernet`, `VlanTag`, `Ipv4`, `UdpPorts`,
   `Udp`), cast from the first bytes of a frame or a packet with zerocopy's `ref_from_prefix`, which fails on too few
   bytes and never reads past them, and to bytes with `as_bytes`. Its users:
   - **the airtime classifier** (ADR-113), through `udp_destination`: where the IPv4 UDP datagram of an Ethernet
     frame goes, past one 802.1Q tag, as soon as UDP's ports are there (4 bytes), not its whole header, so gossip to
     49 destinations is still seen within a 512-byte record (the test
     `gossip_to_49_destinations_is_seen_within_a_records_512_bytes`);
   - **the packet-socket reader** (ADR-121), through `udp_datagram`: version 4, a header of at least 20 bytes, UDP,
     not a fragment, the total length within the bytes and bounding the payload (a frame's padding after it is not
     the packet's), a UDP length of at least 8 and within the packet; neither checksum is checked;
   - **the ARP announcer** (ADR-132), which builds its 42-byte frame from the same `Ethernet` and its own `Arp`
     struct.
2. **Each size and offset is a constant that cites its C expression** in the kernel's uapi headers, as `AGENTS.md`
   (*Constants*) asks: `sizeof(struct ethhdr)`, `offsetof(struct ethhdr, h_proto)`, `sizeof(struct iphdr)`,
   `offsetof(struct iphdr, tot_len)`, `frag_off`, `protocol`, `saddr`, `daddr`, `sizeof(struct udphdr)`,
   `offsetof(struct udphdr, dest)`, `len`, `sizeof(struct in_addr)`, `sizeof(struct arphdr)`, `IPVERSION`,
   `IPPROTO_UDP`, `ETH_ALEN`, `ETH_P_8021Q`, `ETH_P_IP`. `checks.header-numbers` asserts them against the pinned
   kernel's headers, now with `linux/ip.h` and `linux/udp.h` too. **Each struct's layout is asserted against those
   constants** when the crate compiles (`size_of`, `offset_of!`), so a struct that differs from the kernel's fails
   the build, and a constant that does fails the check. What the uapi headers do not name keeps its standard's:
   - the 802.1Q tag (IEEE 802.1Q 9.3): the kernel's `VLAN_HLEN` and `struct vlan_hdr` are in
     `include/linux/if_vlan.h`;
   - IPv4's version and header length (RFC 791 §3.1): bitfields of `struct iphdr`, which have no offset;
   - a fragment's bits (RFC 791 §3.1): the kernel's `IP_OFFSET` and `IP_MF` are in `include/net/ip.h`.
3. **zerocopy** 0.8.66, with `derive` and no default features, joins `[workspace.dependencies]`, and skein-sim
   depends on it. It was already in `Cargo.lock`, through `netlink-packet-generic`, `netlink-packet-route` and
   `wl-nl80211`, so the lock gains no package. Skein's code has no `unsafe`: zerocopy's derives implement its traits
   only for a struct that can be cast soundly (no padding, no alignment, every bit pattern valid), and refuse to
   compile otherwise.
4. **No packet-parsing crate** (etherparse or another): see *Findings* and *Rejected alternatives*.
5. **Behaviour is unchanged.** The parsers' tests stay as they were, and new ones test the module: packets built byte
   by byte, every cut of them, and property tests on random and changed bytes.

## Findings (2026-12-25)
- **The structs against the code they replace** (`origin/main` at 0af6f1b, both parsers copied, with the same
  inputs): no difference on every cut of their seeds, 4 M changed frames, 4 M changed packets and 8 M random byte
  strings (1.7 M frames read as gossip, 1.4 M packets read).
- **etherparse 0.21.2** (the incumbent candidate):
  - **Fit:** it agrees on every case of skein-sim's tests, but needs three adapters: it accepts a UDP length of 0
    (RFC 2675's jumbogram fallback, `transport/udp_slice.rs:31-33`); its lax UDP slice needs all 8 header bytes
    (`:62-69`), so the airtime classifier would read the port itself or see gossip 4 bytes later; and lax parsing
    takes the IP version from the first byte, not the `EtherType` (`lax_sliced_packet_cursor.rs:192-195`).
  - **Panics:** none on 4 M changed inputs, nor in 539 M fuzz executions (libFuzzer, 169 M of them with
    AddressSanitizer and debug assertions); the same harness crashes 0.21.0 within a second, on RUSTSEC-2026-0596.
  - **`unsafe`:** 425 sites in its library code, reads without bounds checks (`get_unchecked`, `from_raw_parts`)
    after one length check, for speed, not because parsing needs them; 94 on the IPv4, UDP and VLAN path, about 280
    in all reachable from `LaxSlicedPacket` and `SlicedPacket`, which pick a parser from the packet's own bytes.
    Three memory-safety advisories in the five weeks before 0.21.2 (RUSTSEC-2026-0596, RUSTSEC-2026-0720,
    RUSTSEC-2026-0721), the first reachable from the entry point skein-sim would use. No `forbid(unsafe_code)`, and
    no fuzz target or Miri run in its CI.
  - **Guarantees and health:** 0.x with five breaking minor releases in two years, no written promise of no panic,
    and the enums a caller matches are not `#[non_exhaustive]`. One maintainer wrote 897 of its 993 commits, and a
    soundness report waited six months for a reply. 15 M downloads, 144 dependents, security fixes backported to
    every release line; MIT OR Apache-2.0, and `cargo-deny` passes 0.21.2. It would add etherparse and arrayvec,
    about 2 s of build.
- **The other crates**, each tried on skein-sim's cases:
  - smoltcp 0.14 (`wire`): refuses any cut packet and ignores 802.1Q tags; its accessors on an unchecked buffer
    panic; 0BSD, which `deny.toml` does not allow, and 7 crates in all, a second major version of bitflags among
    them;
  - pnet_packet 0.35: last released 2024-05; lengths saturate instead of failing; open panic reports;
  - pdu 1.5: skips More Fragments, the total length and the UDP length; one maintainer, one dependent;
  - mutnet 0.7: refuses any cut packet; one maintainer, no dependents, no release since 2024-09;
  - network-types 0.2 (aya): structs read by `read_unaligned`, and its option length underflows;
  - deku 0.21, binrw 0.15: declarations of our own, with proc-macro trees;
  - pktparse 0.7: LGPL-3.0 and ignores the header length; packet 0.1: WTFPL; nex-packet, zero-packet, pktkit:
    little use or other semantics (zero-packet wants checksums and 64-byte frames).
  - Every parser crate needs UDP's whole header before it reads a port.
- **zerocopy 0.8.66:** Google's; its `unsafe` cites Rust's documentation for its soundness, its tests run under Miri
  across targets and memory models, and Kani proves parts of it (its README, *Security Ethos*); 1.37 B downloads;
  BSD-2-Clause OR Apache-2.0 OR MIT.

## Why
- **ADR-081's order** is `std`, a crate the workspace has, a vetted new crate, own code. No parser crate fits the
  airtime classifier, which must read a port from the first bytes of a frame; etherparse, the only one that fits the
  packet-socket reader with few adapters, fails *its `unsafe` is limited to what its job needs*. zerocopy is in the
  lock already, and its job is exactly the part both parsers share: reading typed fields from bytes, safely.
- **The numbers are the layout.** Citing each size and offset (`AGENTS.md`, *Constants*) checks the numbers; asserting
  the structs against them makes the reads follow the numbers, which index arithmetic did not.
- **One module** reads the headers both parsers and the announcer need, so each number is cited once.

## Rejected alternatives
- **etherparse:** see *Findings*: its `unsafe` beyond the job, its recent advisories, a breaking release every 3 to
  8 months and one maintainer, for adapters skein-sim would still own.
- **smoltcp, pnet_packet, pdu, mutnet, network-types, deku, binrw, pktparse, packet:** see *Findings*.
- **Own code with cited constants only, no zerocopy:** the numbers are checked, but reads stay index arithmetic that
  nothing ties to them.
- **A crate for the packet-socket reader and own code for the classifier:** two ways to read the same headers.

## Consequences
- **skein-sim:**
  - `testbed/wire.rs` is new;
  - the airtime classifier (`airtime/payload.rs`), the packet-socket reader (`traffic/multicast.rs`) and the ARP
    announcer (`announce.rs`) use it, and the numbers each copied by hand are cited once there, or in `announce.rs`
    for ARP's;
  - its tests' mutated inputs are shared (`airtime::testing::mutated`).
- **`checks.header-numbers`** configures `include/uapi/linux/ip.h` and `include/uapi/linux/udp.h`.
- **07 §6.2:** zerocopy in the common stack.
