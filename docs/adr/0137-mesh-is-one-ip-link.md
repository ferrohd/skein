# ADR-137 The mesh is one IP link: an on-link /16 over batman-adv, IP routing only between meshes

- **Status:** Accepted
- **Date:** 2026-12-25
- **Amends / supersedes:** amends ADR-051 (the rejected routing alternatives and the scale-out note); explains
  ADR-022, which is unchanged; 03 §1; 04 §3, §7, §17; 11
- **Issue / PR:** #414 (S2.22), from the review of Skein's L3+ design (2026-12-25)

## Decision
1. **The link model.** One batman-adv mesh is one IP link in RFC 4903 §4.1's multi-access link model. Every node's
   `br0` (`bat0` + `usb0`, 04 §7) and every EUD are on it, and any two of them exchange IP packets with no TTL
   decrement: batman-adv is one of the "layer 2 devices (bridges, switches, access points, etc.) in the middle of the
   link". On the mesh link, IPv4 addresses live only on `br0` (04 §7, §9); `mesh24`, `mesh5` and `bat0` carry none.
   A node's other links are separate IP links that never join `br0`: `eth0` (the dev port, or the WAN of a gateway;
   04 §7) and its containers' bridge (ADR-070 D8). IPv6, link-local addresses included, is left to item 6.
2. **One on-link prefix.** `10.73.0.0/16` is on every `br0` and in every EUD's lease (subnet mask 255.255.0.0, DHCP
   option 1, RFC 2132 §3.3). By that mask a host decides that every address of the /16 is on the link and sends to it
   directly, with no router (RFC 1122 §3.3.1.1). This is the case RFC 5889 leaves open (§3, and §4's last
   paragraph): batman-adv makes every address of a connected mesh reachable in one IP hop, so the interface "may in
   such case be configured with an on-link subnet prefix". RFC 5889's `/32` rule (§6.2) is for routers' interfaces on
   links with undetermined connectivity, and Skein runs IP on none (item 1).
   - **Addresses are unique on the link** (RFC 5889 §5): `10.73.N.1` comes from the node ID (ADR-079), with duplicates
     detected via gossip and an ARP probe (04 §9), and each node has an EUD scope of its own, `10.73.N.100–199`.
   - **Two are on every node by design and never on the link:** the anycast service IP `10.73.255.254` on `br0`, for
     which ARP and IP are dropped on `bat0` (04 §7, ADR-065; its details are #425's, S3.08b); and the containers'
     prefix `10.88.0.0/16`, NATed behind `10.73.N.1` (ADR-070 D8).
3. **No multi-link subnet.** The /16 is never split across IP routers or stretched over routed hops (RFC 4903 §4.1:
   "A multi-link subnet model should be avoided."). Skein's multicast keeps TTL 1 (gossip 04 §14, video 07 §7.2, the
   simulator's flows ADR-121 item 4), which holds because the mesh is one link: "Setting TTL/Hop Limit to 1 ensures
   that packets that are sent do not leave the link" (RFC 4903 §2.2).
4. **Where the link ends.** One link per batman-adv mesh, of at most REQ-NET-01's 50 nodes. Beyond that: separate
   meshes, each its own link and prefix, routed between border nodes (04 §17; the batman-adv FAQ). This is not
   planned; the routing protocol and the multicast relay between meshes are left to a future ADR, with Babel the
   candidate (ADR-051). L4 BLOS stays L2 over IP (batman-adv over WireGuard + VXLAN; ADR-034, ADR-043, 04 §18), the
   same idea as Cloud Relay's "Layer 2 abstraction": meshes joined that way are one mesh and one link, within the
   same 50 nodes.
5. **The costs of one broadcast domain are paid at L2:** DAT for ARP; bridge snooping, batman-adv's multicast listener
   announcements and static mdb entries for multicast; bridge filters (04 §7, §8). These are the tools of a
   multi-access link: RFC 4903 §4.3 names multicast learning (IGMP/MLD snooping, RFC 4541) "at a layer 2 intermediate
   device", and RFC 9119 names proxy ARP and snooping for multicast over 802.11, whose broadcasts are sent at a low rate
   and take airtime from everything else. #424 (S3.07b), #426 (S3.08c), #422 (S3.06d), #427 (S3.08d) and #164 detail
   them. DAT departs from RFC 4903 §4.3's advice; see *Where Skein departs from RFC 4903*.
6. **IPv6** is left to the IPv4-only ADR (#415, S2.23).

## Why: standards
Quotes are verbatim, with their section numbers.
- **RFC 4903** "Multi-Link Subnet Issues" (D. Thaler, IAB, Informational, June 2007):
  - §4.1, the model Skein uses: "Multi-access link model: In this model, there can be multiple nodes on the same link,
    including zero or more routers. Data packets sent to the IPv4 link-local broadcast address (255.255.255.255) or to
    a link-local multicast address can be received by all other interested nodes on the link. Two nodes on the link
    are able to communicate without any IPv4 TTL or IPv6 Hop Limit decrement. There can be any number of layer 2
    devices (bridges, switches, access points, etc.) in the middle of the link."
  - §4.1, the model Skein avoids: "A multi-link subnet model should be avoided."
  - §1 names MANETs among the places the multi-link subnet comes up: "The notion also arises in Mobile Ad-hoc NETworks
    (MANETs) with proposals that an entire MANET is a subnet, with routers doing layer 3 forwarding within it." Skein's
    mesh is not that: batman-adv forwards below IP, so the subnet is one link and no router forwards within it.
  - §2.2, why TTL 1 depends on the link: "Setting TTL/Hop Limit to 1 ensures that packets that are sent do not leave
    the link". Programmers learn it of the subnet, as from Stevens' "Unix Network Programming", which RFC 4903 quotes
    "regarding IP_MULTICAST_TTL and IPV6_MULTICAST_HOPS": "If this is not specified, both default to 1, which restricts
    the datagram to the local subnet." On a multi-link subnet the two differ; on Skein's mesh they are the same.
  - §4.3, multicast learning in this model: "In the multi-access link model, IPv6 ND traffic can be reduced by using
    well-known multicast learning techniques (e.g., [RFC4541] at a layer 2 intermediate device (bridge, switch, access
    point, etc.)." (the parenthesis is not closed in the RFC).
- **RFC 5889** "IP Addressing Model in Ad Hoc Networks" (E. Baccelli, M. Townsley, Eds., Informational, September
  2010):
  - Abstract, its scope: "This document describes a model for configuring IP addresses and subnet prefixes on the
    interfaces of routers which connect to links with undetermined connectivity properties."
  - §1: "Ad hoc networks are typical examples of networks with undetermined link-level connectivity." It sets the
    prefixes of hosts apart: "automatic configuration of the prefixes used for general applications is considered as a
    problem that is separable from that of automatic configuration of addresses and prefixes necessary for routing
    protocols to function."
  - §3: "When more specific assumptions can be made regarding the connectivity between interfaces or the (persistent)
    reachability of some addresses, these should be considered when configuring subnet prefixes."
  - §4, the rule for a link that allows no such assumptions: "no on-link subnet prefix should be configured on such an
    interface." Then: "Note that if layer 2 communication is enabled between a pair of interfaces, IP packet exchange is
    also enabled, even if IP subnet configuration is absent or different on each of these interfaces." And the case
    Skein is in: "Also note that if, on the contrary, assumptions can be made regarding the connectivity between
    interfaces, or regarding the persistent reachability of some addresses, these should be considered when
    configuring IP subnet prefixes, and the corresponding interface(s) may in such case be configured with an on-link
    subnet prefix."
  - §5: "an IP address assigned to an interface that connects to a link with undetermined connectivity properties
    should be unique, at least within the routing domain."
  - §6.2: "Any subnet prefix configured on this interface should be 32 bits long." Whose interface, §6 says: "an
    interface of a router, when that interface connects to a link with undetermined connectivity properties".
  - RFC 5889 is the only RFC of the IETF's AUTOCONF working group, concluded on 2012-03-06 (its datatracker history).
- **RFC 6606** §3 "Design Space" (Informational, May 2012) names the two ways to forward over several hops: "The
  mesh-under approach performs the multi-hop communication below the IP link. … A 6LoWPAN would therefore be seen as a
  single IP link." batman-adv is mesh-under.
- **RFC 6621** "Simplified Multicast Forwarding" (Experimental, May 2012), the multicast forwarder a routed mesh would
  need (`nrlsmf`), abstract: "It is mainly applicable in situations where efficient flooding represents an acceptable
  engineering design trade-off." ADR-042 rules out deliberate flooding.
- **RFC 1122** §3.3.1.1, a host's on-link decision: "If the IP destination address bits extracted by the address mask
  match the IP source address bits extracted by the same mask, then the destination is on the corresponding connected
  network, and the datagram is to be transmitted directly to the destination host." **RFC 2132** §3.3, the DHCP option
  that gives the mask: "The subnet mask option specifies the client's subnet mask as per RFC 950 [5]."
- **RFC 9119** "Multicast Considerations over IEEE 802 Wireless Media" (Informational, October 2021):
  - §1: "Multicast over Wi-Fi has often been plagued by such poor performance that it is disallowed."
  - §3.1.3: "Transmissions at a lower rate require longer occupancy of the wireless medium and thus take away from the
    airtime of other communications and degrade the overall capacity."
  - §4.1, among Proxy ARP's benefits: "Reduced broadcast traffic (transmitted at low MCS) on the wireless medium."
- **Linux `Documentation/networking/batman-adv.rst`:** "It emulates a virtual network switch of all nodes
  participating. Therefore all nodes appear to be link local, thus all higher operating protocols won't be affected by
  any changes within the network."
- **The batman-adv FAQ**, "How do I announce IP subnets using batman-adv?":
  - "Batman-adv is a OSI layer 2 routing protocol and it does not handle IP subnets at all. If you want to do IP
    subnetting, the suggestion is to split the mesh network in different sub-meshes (e.g. different ESSID/BSSID), and
    run a batman-adv instance in each of them."
  - An IP routing protocol on the border nodes then "will see each of the batman-adv mesh network like a single link
    towards the other (border) nodes in that network."
  - "It is extremely important to do not run any layer3 mesh routing protocol on top of nodes using batman-adv: this
    would result in wrong link quality computation by the overlying protocol which will see the whole batman-adv
    network as a single link (even if a path to a node is made up by multiple hops)."

## Why: Skein
- ATAK SA (239.2.3.1) and GeoChat (224.10.10.1), the PTT talkgroups (239.73.16.n) and gossip (239.73.0.1) are
  multicast. Skein delivers them by bridge snooping, batman-adv's multicast listener announcements and static mdb
  entries on `usb0` (ADR-042, ADR-057, 04 §8), all of which assume one link, and its own senders use TTL 1 (item 3).
- EUDs get no router by default (REQ-NET-03, 04 §7), yet reach the whole /16 on the link: in the VM test `mesh-3`, EUD 1
  pings EUD 7 across two hops (`nix/tests/vm/mesh-3.py`). With per-node prefixes they would need a router or classless
  static routes (DHCP option 121, RFC 3442). AREDN shows the cost: its nodes' DHCP servers give their LAN devices routes,
  and "some LAN devices (such as certain IP cameras) may not support DHCP option 121, so they will require a default
  route in order to access the mesh network" (AREDN node administration guide). Whether phones honour option 121 is
  not claimed either way.
- batman-adv bonds both bands under one originator (`mesh24` primary, 04 §5), with fast repair (ADR-038) and
  listener-aware multicast (ADR-042), in one kernel module.
- A partition is a cut cable on a switched LAN: IP sees hosts on the link become unreachable, and nothing in IP has to
  reconverge when the halves merge. The address plan (node addresses from node IDs, a DHCP scope per node) keeps the
  merged halves free of duplicate addresses (T4).

## Why: prior art
04 §17 has the table, with the sources in 11. Quotes:
- **Silvus**, its MANET primer: "To enable the most flexibility and ease of use, the best choice is to have the entire
  MANET network appear as if it is a single Layer 2 networking switch."
- **Persistent Systems**, Cloud Relay (Wave Relay over IP): "Yes, Cloud Relay provides a Layer 2 abstraction so your
  devices around the world communicate as if they were connected to an Ethernet switch. All Wave Relay devices on the
  network can operate in a single, large IP subnet."
- **Freifunk Gluon** ran an experimental Babel mesh: IPv6 only inside the mesh, host routes for clients (l3roamd) and a
  daemon that forwards multicast "to all other nodes" (mmfd); IPv4 clients would need clat/plat, with "a single exit at
  the moment" (l3roamd README). v2025.1: "Babel protocol support has been dropped (#3105)"; "The experimental and
  unmaintained support for the Babel mesh routing protocol has been removed from Gluon." PR #3105 (merged 2024-01-07)
  closed issue #959, titled "babel-mesh requires igmp_snooping = 0 on br-client".
- **AREDN**, an amateur radio network in which each node routes a LAN subnet of its own (its node administration
  guide), went the other way, to L3 only: 4.26.1.0, "Babel only routing. OLSR is no longer available."; of batman-adv,
  "Unfortunately this protocol is not a good fit for AREDN as it primarily focuses on level-2 wireless networking."
  Skein is one team's mesh of 10–50 nodes.
- **The IETF's MANET working group** chose layer 3 in 1997 (minutes, August 1997): "The consensus of the working group
  was to implement routing as a layer 3 function." The same minutes record the path Skein takes: "Numerous multihop
  wireless networks have implemented routing at the layer 2 subnet level with a mapping to IP only at the edges such
  as the NTDR network." The IETF's MANET protocols serve routed networks of routers; Skein's mesh carries one team's
  EUDs, which have no router, on one link, and its edge toward routed networks is the NAT gateway (ADR-043).
- **Where L3 is required:** a radio that must be a router in a routed WAN (Price and McHuen, NPS master's thesis, 2009:
  "Every node in a tactical mesh network must be a router."). Skein's edge toward a routed WAN is the NAT gateway
  (ADR-043), not a routed enclave.

## Where Skein departs from RFC 4903
RFC 4903 §4.3 advises against a layer 2 device that answers ARP from a cache: "For IPv4 (where no Secure ARP exists),
the IAB recommends that protocol designers avoid having a device respond from its cache in cases where a node can
legitimately move between layer 2 segments of the link without any layer 2 indications at the layer 2 intermediate
device." batman-adv's distributed ARP table (DAT, on in 04 §5) is such a cache. Skein keeps it, because none of its
answers goes stale unnoticed (batman-adv 2026.4, the pinned source):
- **A host that moves keeps its answer.** DAT maps an address to a MAC; where that MAC is, is the translation table's,
  which learns a move at the new node's bridge and announces it (`batadv_send_roam_adv`, `translation-table.c:921`).
- **An address does not change its MAC unnoticed.** A node's address is fixed by its node ID (`10.73.N.1` and
  `02:73:00:NN:00:01`, 04 §9). An EUD's comes from its node's own scope, so an EUD on another node has another address,
  and a new EUD gets an old EUD's address only after dnsmasq has freed its lease (12 h unless released, 04 §7). DAT
  takes the sender of every ARP packet it sees (`distributed-arp-table.c:1271`, `:1376`, `:1445`, `:1529`), and every
  entry expires after 5 minutes (`BATADV_DAT_ENTRY_TIMEOUT`, `main.h:39`).
- **A miss is broadcast,** after 250 ms (`ARP_REQ_DELAY`, `main.h:94`), as §4.3 suggests: "when no cache entry for a
  given request is found, protocol designers may specify that a node broadcast the request to all nodes."

## Rejected alternatives
- **Routed per-node prefixes** (Babel or OLSRv2 (RFC 7181, with NHDP, RFC 6130) between nodes, `/32` on the radio
  interfaces as RFC 5889 §6.2 says): EUDs get no router (REQ-NET-03), so they would lose the rest of the mesh, or need
  option 121 routes, as AREDN's LAN devices do. Skein's TTL-1 multicast (gossip, video) and the ATAK groups would need a
  multicast router or forwarder. batman-adv's one originator across `mesh24` and `mesh5`, its fast repair (ADR-038) and
  its listener-aware multicast (ADR-042) would be replaced by user-space daemons.
- **Babel over `bat0`:** every node is one hop away on `bat0`, so Babel's metric sees nothing of the paths below it;
  the batman-adv FAQ: "It is extremely important to do not run any layer3 mesh routing protocol on top of nodes using
  batman-adv". Trellis rejects it for its default route for the same reason (§8.7).
- **Host routes for clients** (Gluon's Babel mesh: l3roamd, mmfd): two more daemons and an IPv6-only mesh, where IPv4
  clients need clat/plat with a single exit; mmfd forwards multicast to all other nodes. Gluon removed its Babel mesh as
  "experimental and unmaintained" (v2025.1).
- **A multi-link subnet** (one /16 over routed hops): "A multi-link subnet model should be avoided." (RFC 4903 §4.1);
  it breaks the scope of TTL 1 (§2.2).
- **NAT per node:** EUDs cannot be reached, and there is no multicast between nodes (Trellis §8.7).
- **RFC 5889 to the letter** (`/32` on every interface, no on-link prefix): RFC 5889 is for routers' interfaces on links
  with undetermined connectivity, and Skein runs IP on none; its §3 and §4 allow an on-link prefix where connectivity
  can be assumed.
- **Cooperative relay without routing** (TrellisWare's Barrage Relay): an SDR waveform, permanently out of scope
  (ADR-033).
- ADR-051's list (Yggdrasil, Babel, OLSRv2, BMX7, 802.11s HWMP, cjdns, Reticulum) stands.

## Consequences
- 02 marks ADR-051. 03 §1 says how nodes forward. 04 §3 (principle 1), §7 (DHCP option 1) and §17 (the link model,
  the new rows, the prior-art table, the batman-adv FAQ on the scaling path) and 11 (glossary rows, references) cite
  this ADR. No code, test, value or behaviour changes.
- The L2 costs (ARP, IGMP/MLD queries, mDNS and LLMNR, floods from EUDs, bridge loop avoidance's hold at start-up) are
  #424's (S3.07b), #426's (S3.08c), #422's (S3.06d), #427's (S3.08d) and #164's.
- Growing past 50 nodes needs a future ADR: routing between meshes and its multicast relay.
- IPv6 goes to #415 (S2.23).
