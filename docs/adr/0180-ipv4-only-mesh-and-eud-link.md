# ADR-180 IPv4 only on the mesh and the EUD link: no IPv6 crosses `bat0`, and the node sends none

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-022 (the mesh carries no IPv6), ADR-042 (no MLD querier; the bridge filter) and
  ADR-100 (the static mesh disables IPv6, S2.24); settles what ADR-137 item 6 left to it; 01 REQ-NET-03; 04 §1, §5,
  §7, §8, §9, §11, §17, §18; 07 §7.4, §7.6; 08 §3, §4; 09 2.2; 10 N4; 11; 12 §5
- **Issue / PR:** #415 (S2.23); follow-ups #416 (S2.24), #45 (S3.02), #47 (S3.04), #50 (S3.07), #51 (S3.08), #52
  (S3.09), #53 (S3.10), #54 (S3.11), #57 (S3.14), #77 (S6.02)

## Decision
Owner decisions on #415: D1 A, D2 A2, D3 N1, D4 Q1, D5 W1, D6 T35, D7 (the kernel unchanged), D8 a sketch.
1. **IPv4 only on the mesh and the EUD link.** No IPv6 frame crosses `bat0`, and the node sends no IPv6 on `mesh24`,
   `mesh5`, `bat0`, `br0` or the EUD port (`usb0`, or the EUD NIC on x86-bench). `lo` keeps `::1`; the development
   port `eth0` is unchanged; the gateway's WAN follows item 6.
2. **Only IPv4 and ARP cross `bat0`** (D2 A2). The bridge filter drops every other EtherType on `bat0`, in its forward
   chain both ways and in its input and output chains:
   ```
   iifname "bat0" ether type != { ip, arp } drop
   oifname "bat0" ether type != { ip, arp } drop
   ```
   - It covers what the bridge forwards from the EUD and from the mesh, VLAN-tagged frames included: `ether type`
     reads the tag's EtherType.
   - It replaces 04 §7's drop of IPv6 router advertisements, and the EUD's IPv6 never leaves its node, so the `ip6
     dscp` rewrite goes too.
   - DHCPv6 never reaches batman-adv's gateway handling either (Findings).
3. **The node's own interfaces** (D3 N1). Whatever first brings `mesh24`, `mesh5`, `bat0`, `br0` or the EUD port up
   writes `net.ipv6.conf.<if>.disable_ipv6 = 1` before the link goes up:
   - every time the interface is created, driver reloads included;
   - after any move into another network namespace, which resets it.

   The bridge filter cannot do this part: what these interfaces send themselves leaves through their own transmit
   path, past every bridge hook.
   - Where systemd-networkd manages `br0`, `bat0` or a batman hard interface (`BatmanAdvanced=`), its `.network` sets
     `LinkLocalAddressing=no` and holds no static IPv6 configuration. Otherwise networkd writes `disable_ipv6 = 0`.
   - networkd never writes `disable_ipv6 = 1`, so an interface it creates and brings up (04 §5 has it make `bat0` and
     the bridge) comes up with IPv6 at the default. With no address, that interface sends nothing: it joins only
     ff01::1 and ff02::1, which Linux never reports, and starts no DAD or router solicitation (Findings). radiod
     writes `disable_ipv6 = 1` when it adopts it (item 9).
   - `net.ipv6.conf.all.forwarding` stays 0.
4. **No IPv6 to the EUD.** dnsmasq does DHCPv4 only: no IPv6 `dhcp-range`, no router advertisements (`enable-ra`),
   never DHCP option 108 (RFC 8925). No daemon sends router advertisements (no networkd `IPv6SendRA`).
5. **No MLD querier** (D4 Q1).
   - `br0` has no IPv6 address, so the bridge sends no MLD query.
   - batman-adv then announces `WANT_ALL_IPV6`, which costs nothing while no IPv6 enters `bat0`.
   - The IGMP querier is #424's to design (S3.07b, provisional ADR-143).
6. **The gateway's WAN is IPv4 only** (D5 W1): a DHCPv4 client and `disable_ipv6 = 1` on the WAN (S6.02).
7. **The kernel is unchanged** (D7): `CONFIG_IPV6=y`. The simulator's EUD namespaces keep IPv6 on and send it as phones
   do, so the filter meets real traffic.
8. **Tests** (D6): a new T35, "IPv4-only mesh" (VM, Sim):
   - VM test `ipv4-only` (S3.09);
   - `mesh-3`'s and `sim-airtime`'s checks from S2.24;
   - in every scenario, an assert of `frames` of `non-batman` max 0 (S3.14).
9. **In Rust, the code cannot express what this ADR forbids** (AGENTS.md *Make invalid states unrepresentable*: proof
   types and closed sets; ADR-175 items 3 and 4; rust-skills `api-parse-dont-validate`, `type-no-stringly`,
   `type-newtype-validated`). Breaking the decision then takes a change to a type, which a reviewer sees. The names
   below are illustrative; the shapes are the decision.
   - **IPv6 off is a proof that radiod's commands carry** (S3.02, S3.07, S3.08, S6.02), as ADR-175 item 3's
     `Command::JoinMesh5(clearance)` carries the state after CAC. skein-radio-core plans from what the shell observes
     (ADR-175 item 4):
     - **Observed:** the shell reads each interface's `disable_ipv6` (`mesh24`, `mesh5`, `bat0`, `br0`, the EUD port,
       the WAN) and hands the core an `Ipv6::On` or `Ipv6::Off` with the interface's index, parsed at the boundary.
     - **The proof:** only the core's observation module makes an `Ipv6Off`, from an `Ipv6::Off` observation. Its
       constructor is private, as only `skein-common` makes its `Ground` and `Mesh5Plan`.
     - **The commands:** bringing a link up and enslaving it (as a bridge port or a batman hard interface) take an
       `Ipv6Off`. So the core cannot plan either before it has observed IPv6 off. For an interface observed with
       `Ipv6::On` it plans the sysctl write instead, and the next observation brings the proof (level-triggered).
     - **Staleness:** the proof names the interface by its index. A namespace move, deletion or driver reload changes
       the device, so an older proof names a device the shell no longer finds, and the command fails with its reason
       instead of bringing up another.
     - **Pinned by doc tests**, their error codes checked (`checks.cargo-doctest-codes`): `compile_fail,E0624` for
       making an `Ipv6Off` outside the observation module, and `compile_fail,E0308` for a link-up command given an
       interface index instead of the proof.
     - **In the shell:** the sysctl write is a narrow port trait in radiod's shell (ADR-175 item 6). Its fake records
       every write and every link-up in order. The interface's name is a validated newtype (1 to `IFNAMSIZ` − 1 bytes,
       as skein-sim's `IfName`), and the sysctl path is built from it, never from a string.
   - **The bridge filter's EtherTypes are a closed enum** (S3.09): `MeshEtherType { Ipv4, Arp }`, the only types the
     `bat0` rules let through, with strum text forms (`ip`, `arp`) and their round-trip test. skein-radio-core's
     ruleset renderer builds the rules from its variants and always emits them: no option or flag leaves them out. The
     ruleset's insta golden file pins them.
   - **dnsmasq's configuration has no IPv6 to express** (S3.11; rendered by skein-radio-core). Its range is
     `skein-common`'s `DhcpPool` (`Ipv4Addr`). Its DHCP options are a closed enum of those Skein sends (subnet mask,
     router, DNS, interface MTU), with no variant for option 108. No type holds an IPv6 range or router
     advertisements. The configuration's insta golden file pins the rendered file.
   - **networkd's files have no IPv6 to express** (S3.07, S3.08). The `.network` type has no field for link-local
     addressing or an IPv6 address: it always renders `LinkLocalAddressing=no`, and its addresses are `Ipv4Addr`.
   - **Node addresses are `Ipv4Addr`** wherever they cross a function boundary in node code, as `skein-common`'s
     address plan already returns (`identity/address.rs`). `IpAddr` and `Ipv6Addr` appear only where input is
     parsed, and that parsing refuses IPv6 with a reason.
10. **Revisit with a new ADR, along the sketch below,** when:
   - ATAK, iTAK or a planned app needs IPv6;
   - a deployment requires IPv6 EUDs;
   - a buyer's checklist requires IPv6 (US federal buyers: OMB M-21-07, USGv6).
11. **Future dual-stack: a sketch** (illustrative, not planned).
    - **The prefix:** a ULA /48 (RFC 4193) whose Global ID is a hash of the mesh ID. That is pseudo-random as RFC 4193
      §3.2.1 asks, unless the mesh ID is a shipped default. LibreMesh derives its ULA from its SSID's MD5 the same way.
      An exact, ADR-078-style specification comes only with an implementation.
    - **Per node:** node N's /64 is subnet ID N on its `br0`, advertised to its EUD only. The router advertisement has
      router lifetime 0 (RFC 7084 ULA-5), a PIO for the /64, a route information option for the /48 (RFC 4191) and
      RDNSS (RFC 8106), each lifetime ≥ 180 s. Thread border routers advertise the same to phones (SNAC, RFC 10075).
    - **Across the mesh:** nodes route each other's /64 statically by node ID, with permanent neighbour entries for
      `02:73:00:NN:00:01`. No ND, MLD or router advertisement crosses `bat0`, and the bridge filter lets through only
      IPv6 unicast between node MACs.
    - **Android** would stay IPv4-provisioned, as it counts only a global address, but would configure the ULA. netd
      accepts route options of /48 to /64, so it would also install the /48 route. Stock Linux hosts ignore a /48 route
      option (`accept_ra_rt_info_max_plen` is 0).
    - **RFC 10076** (2026) ranks a ULA known from a route option above IPv4, so hosts that implement it prefer the ULA
      when a name has both A and AAAA records.
    - **Not covered:** ATAK stays IPv4; gateway IPv6 (NPTv6 or DHCPv6-PD).

## Findings
Re-verified on 2026-12-30 against the versions Skein pins: Linux 7.4, batman-adv 2026.4, systemd 262.2, nftables 1.1.7
(nixpkgs `2b3e32f3`), android-17.0.0_r2 and ATAK-CIV 5.5.1.11.
- **The plan assumed IPv6 without deciding on it.**
  - The only written reason for IPv4 was one cell of 04 §17's Yggdrasil row.
  - ADR-042's "IGMP/MLD querier" needs IPv6 on `br0`: the bridge builds an MLD query only from an address of `br0`'s
    own (`net/bridge/br_multicast.c:1173-1178`).
  - The bridge filter had two IPv6 rules: the `ip6 dscp` rewrite and the router-advertisement drop.
- **The image runs IPv6 everywhere.**
  - `IPV6 = yes` (`nix/pkgs/linux-skein/fragments/network.nix:12`), and no IPv6 sysctl is set anywhere.
  - The static mesh brings its interfaces up with IPv6 on.
  - Bridge ports and batman hard interfaces get a link-local address and send DAD, MLD reports and router
    solicitations: only bonding, net_failover and netvsc set `IFF_NO_ADDRCONF` (`net/ipv6/addrconf.c:3468`, `:3741`).
  - Router solicitations never stop (`MAX_RTR_SOLICITATIONS -1`, `include/net/addrconf.h:5`); they back off to
    3600 s. `ip-sysctl.rst`'s "Default: 3" is stale.
- **Measured in the simulator:**
  - MLD reports to ff02::16 on the mesh interfaces, 40 frames in 2 minutes, as `non-batman` (ADR-113);
  - a router solicitation in a multicast packet (`crates/skein-sim/src/testbed/airtime/recorded.rs`).
- **batman-adv handles IPv6 on a bridged mesh in its costliest ways** (`net/batman-adv/`):
  - MLD reports always flood (`multicast.c:1073-1074` → `:1248-1249`).
  - ff02::1 is unsnoopable and floods (`:1084`, `:1264-1265`).
  - Without an MLD querier every node wants all IPv6 (`:324-327`). So every neighbour solicitation, router
    solicitation and mDNS-v6 packet goes to every node: in the multicast packet type when it fits (ADR-171), else
    flooded.
  - DAT is ARP only (`distributed-arp-table.c:1098`). IPv6 neighbour discovery for DAT was proposed in 2013 and never
    merged.
- **DHCPv6 could cross the mesh.** With `gw_mode client`, batman-adv sends DHCPv6 Solicits unicast to the gateway
  (`gateway_client.c:645-650`, `mesh-interface.c:314-343`, `:405-409`). 04 §7 dropped only UDP 67/68.
- **`disable_ipv6`** (Linux 7.4):
  - **Written while the interface is down:** nothing is sent when it comes up (`addrconf.c:3738-3739`,
    `ip6_output.c:241-246`).
  - **Written while it is up:** the addresses go and no last frame leaves (`addrconf.c:6430-6481`).
  - **A move into another namespace resets it** to that namespace's default (`net/core/dev.c:13095-13157`,
    `addrconf.c:398`). A new namespace starts from the compiled 0, whatever the host sets (`addrconf.c:7466-7490`).
  - **It does not stop the bridge forwarding IPv6 between ports** (`dev.c:6330-6336`), hence item 2.
  - **IPv6 on, but no address** (`addr_gen_mode` none, which networkd's `LinkLocalAddressing=no` sets):
    - the interface joins only ff01::1 and ff02::1 (`addrconf.c:475-482`; ff02::2 only with forwarding on, which item
      3 keeps off), and MLD never reports those two (`mcast.c:912-914`);
    - with no address there is no DAD and no solicited-node group (`addrconf.c:2282`);
    - router solicitations need a link-local address (`addrconf.c:4389-4396`).

    So the interface sends no IPv6 (inference from the source; T35 checks it).
- **The bridge rule** (nftables 1.1.7, Linux 7.4):
  - `ether type != { ip, arp }` loads. For a frame whose VLAN tag sits in the skb's metadata, nftables rebuilds the
    header, so the rule reads the tag's EtherType (`net/netfilter/nft_payload.c:149-183`) and drops tagged frames.
  - A1's `ether type ip6` lets tagged IPv6 through, and `vlan type ip6` still lets 802.1ad-tagged IPv6 through.
  - batman-adv's own frames through the bridge are ARP: BLA claims, announcements and loop detection
    (`bridge_loop_avoidance.c:355-369`, `:1437-1443`) and DAT replies (`distributed-arp-table.c:1204-1213`).
  - batman-adv's own packets never pass the bridge (`mesh-interface.c:262-276`).
- **systemd-networkd** (262.2):
  - On a link it manages, it writes `disable_ipv6 = 0` when link-local addressing or any static IPv6 configuration is
    on (`networkd-sysctl.c:261-274`, `networkd-link.c:126-148`), and it never writes 1.
  - `LinkLocalAddressing=` defaults to `ipv6` except on bridge ports (`Bridge=`), `KeepMaster=` links and bonds
    (`networkd-network.c:184-204`). So `br0`, `bat0` and the batman hard interfaces need `no`.
- **Phones:**
  - **ATAK-CIV is IPv4 only:** `commoncommo/core/impl/netsocket.cpp:12-13` (`//#define COMMO_USE_IPV6 1`),
    `netsocket.h:260`, `:269` ("Currently only supports IPv4"), `NetworkUtils.java:172`; atak-civ#335 is unanswered.
    TAK Server's SA example is 239.2.3.1.
  - **Android** counts IPv4 alone as provisioned (`IpClient.isProvisioned`). It always runs IPv6 on Ethernet and can't
    be stopped from sending router solicitations, DAD and MLD. It counts IPv6 as provisioned only with a non-ULA
    global address, a default route and DNS (`LinkProperties.java:1040-1047`, `LinkAddress.java:479-499`).
  - **Option 108:** Android asks for it, and when a server offers it, gives up IPv4 for at least 300 s
    (`DhcpPacket.java:94`, `:333`). iOS 15.7 and later honour it too.
- **Prior art:**
  - **Freifunk Gluon,** the one batman-adv deployment with bridged IPv6 at scale, needs all of this:
    - a multicast allow-list with a default drop;
    - IGMP and MLD segmented at `bat0`, with a querier on every node;
    - workarounds for Android, which ignores MLD queries while asleep;
    - an out-of-tree batman-adv patch ("noflood");
    - filtering recommended from about 50 nodes.
  - **Meridian Trellis** filters router advertisements and DHCPv6 and keeps IPv6 on its bridge for an MLD querier;
    IPv6 mDNS, LLMNR and SSDP still flood.
  - **AREDN** sends no router advertisements or DHCPv6 to clients. Since its move to Babel it relies on IPv6
    link-local, one hop, routed.
  - **Tactical radios** (Wave Relay, Silvus, TrellisWare, Doodle Labs) list "IPv4/IPv6": as Layer 2 bridges they pass
    whatever their users' devices send. None publishes guidance to turn IPv6 off.

## Why
- **Every IPv6 frame on the air is overhead.** No Skein service and no EUD application uses IPv6, and T11 counts these
  frames in `flood`, `multicast` and `non-batman`.
- **Zero is testable;** a deny-list isn't. One EtherType rule and one sysctl per interface, against a list of IPv6
  classes that keeps growing (Gluon).
- **No MLD querier to run** for a protocol that never crosses the mesh, and no IPv6 groups in batman-adv's translation
  table (`multicast.c:444-445`).
- **EUD safety:** no router advertisement or option 108 changes how a phone routes, or makes it drop IPv4.
- **A design on record for later,** so a future IPv6 feature doesn't default to bridged IPv6 with MLD, the costly path.

## Rejected alternatives
- **B, targeted filters** (Gluon, Trellis):
  - a deny-list leaves IPv6 mDNS, LLMNR, SSDP, neighbour discovery and ff02::1 crossing the mesh;
  - Gluon's working answer adds an allow-list, a querier on every node and an out-of-tree batman-adv patch, a kernel
    change (`risk:high`);
  - it needs an MLD querier and IPv6 groups in the translation table.
- **C, dual-stack now:**
  - no v1 consumer;
  - a ULA alone never counts as provisioned on Android;
  - router advertisements on the EUD link touch ADR-065's default-route policy;
  - more radiod work and tests.
- **A1, `ether type ip6 drop`:** tagged IPv6 crosses, even with `vlan type ip6` added (802.1ad).
- **N2, `net.ipv6.conf.default.disable_ipv6 = 1`:**
  - it misses interfaces created before `systemd-sysctl` runs (the simulator's `usb0`);
  - a new namespace starts from 0 whatever the host sets;
  - it changes every later interface (podman, USB WAN adapters).
- **N3, `networking.enableIPv6 = false`:** it also removes `::1` and IPv6 on the development port.
- **N4, per-interface sysctls applied by udev:** the simulator's containers have no udev (ADR-100).
- **Q2, link-local on `br0` for an MLD querier:** a querier for a protocol that never crosses the mesh, and it pulls MLD
  reports from the phone for nothing.
- **W2, the WAN as the uplink offers it:** IPv6 would half-work on the WAN. 04 §11 drops what is not established or
  related, neighbour discovery and router advertisements included (inference).
- **`CONFIG_IPV6=n`:**
  - the simulator's EUDs must send IPv6 as phones do;
  - kernel configuration is `risk:high`;
  - dual-stack would need it back.
- **Runtime checks in radiod** (reading `disable_ipv6` before link-up, or a flag on the link): a new code path can
  forget the check, and a flag still lets "up with IPv6 on" be written. Item 9's proof makes it a compile error.
- **Extending T4:** T4 is DHCP isolation. IPv4-only is wider: the node's own interfaces and the simulator's
  `non-batman` frames.

## Consequences
- **Plan text:**
  - 01 REQ-NET-03 and the unscheduled candidates.
  - 04:
    - §1;
    - §5 (networkd);
    - §7: the querier, dnsmasq and sysctl lines, and the `bat0` rules; the `ip6 dscp` and router-advertisement rules
      removed;
    - §8;
    - §9 (an IPv6 row);
    - §11 (the WAN);
    - §17;
    - §18 (the sketch).
  - 07 §7.4 and §7.6; 08 T35 and the `ipv4-only` and `dhcp-isolation` rows; 09 2.2; 10 N4.
  - 11: the IGMP querier, plus ULA, RIO and RDNSS.
  - 12 §5 rows S2.23, S2.24, S3.02, S3.04, S3.07, S3.07b, S3.08, S3.09, S3.09c, S3.10, S3.11, S3.14 and S6.02.
  - Markers: ADR-022 and ADR-042 in 02, and ADR-100's heading.
- **The `kernel` VM test** loads the `bat0` rules of item 2.
- **Interactions:**
  - **ADR-132:** an EUD's router solicitations no longer teach batman-adv's translation table the EUD's MAC (ADR-132
    Findings). Its first IPv4 or ARP frame across `bat0` does that instead, and in the simulator ADR-132's
    announcements do.
  - **The querier issues:** #424 (S3.07b) and #429 (S3.09c) need no MLD half (#424's D5 (ii)). The MLD query drops of
    #426/#428 (S3.08c, S3.09b) are theirs to keep or drop. ADR-142 (#422) keeps its IPv6 rules by its own choice.
- **Issues amended** (the amendments comment on #415, with this ADR's number and T35):
  - **#416 (S2.24):** item 3 in the static mesh.
  - **#45 (S3.02), #50 (S3.07), #51 (S3.08):** item 3 for the interfaces each creates, with item 9's proof;
    #50 and #51 also render networkd's files with no IPv6 field; #51 leaves the querier to #424 and #429.
  - **#47 (S3.04):** `mesh-3`'s IPv6 checks stay green.
  - **#52 (S3.09):** item 2, built from item 9's `MeshEtherType`, and VM `ipv4-only`.
  - **#53 (S3.10):** no `ip6 dscp` rewrite.
  - **#54 (S3.11):** item 4, with item 9's configuration types.
  - **#57 (S3.14):** `non-batman` max 0.
  - **#77 (S6.02):** item 6, the WAN brought up with item 9's proof.
- **Risks:**
  - The `bat0` rules also drop priority-tagged (VID 0) and VLAN-tagged frames from an EUD. Android sends none on USB
    Ethernet (inference).
  - A networkd `.network` that turns on link-local or static IPv6 on a mesh or bridge interface brings IPv6 back. T35
    catches it.
  - A buyer's checklist that requires IPv6 reopens this ADR (item 10).
