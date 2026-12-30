# ADR-093 skein-sim's testbed: names and addresses, radios told apart by address, one run at a time, rust-netlink **[Amended by ADR-108: a socket per node's radios; ADR-158: item 5, the teardown detaches every node, then releases the radios at once; ADR-178: consequences, the generic netlink, nl80211 and batman-adv code in `skein-netlink`]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-090's consequences for S2.02 (the netlink crates); 08 §2.1; 07 §6.2/§6.3;
  12 §5 (S2.02 split into S2.02a/S2.02b/S2.02c; S2.03, S2.10, S2.11)
- **Issue / PR:** #28 (S2.02a)

## Decision
Owner decisions while planning S2.02.
1. **S2.02 is split** into three parts:
   - S2.02a: radios, namespaces and EUD links, `skein-sim run` and `skein-sim clean`;
   - S2.02b: wmediumd per run, with one medium per band (#211);
   - S2.02c: the node containers.

   S2.03 needs S2.02b and S2.02c; S2.10 and S2.11 need S2.02c.
2. **Names and addresses** of node N's testbed:

   | Thing | Name | Address |
   |---|---|---|
   | Node's network namespace | `skein-<N>` (`/run/netns`, as `ip netns` keeps them) | — |
   | Radios | `skein-<N>-mesh24`, `skein-<N>-mesh5` | permanent address: the band's 04 §9 MAC, `02:73:00:NN:00:24` / `:05` |
   | EUD port (in the node's namespace) | `usb0`, down: the node brings it up | `02:73:00:NN:00:0E` (04 §9, device side) |
   | EUD's namespace | `skein-<N>-eud`, only for a node with an `eud` | — |
   | EUD's end | `eth0`, up while the EUD is attached | `02:73:00:NN:00:0F` (04 §9, the fallback with no EEPROM, ADR-070 D6) |

3. **A node tells its radios apart by their permanent address.** hwsim radios support every band, so the band is in
   the address: `MacAddress::decode` gives the node and the band. An interface made on the radio without a MAC of
   its own gets that address, which is the station wmediumd knows (08 §2.3). S2.03 and the hwsim quirk module (S3.03)
   rely on it; the names are for people.
4. **Radios** are created over hwsim's generic netlink in simhost's namespace (ADR-090):
   - one channel, so no channel contexts, which radar simulation needs (08 §2.2);
   - no default interface: the node makes its own, as `skein-radiod` does on hardware;
   - destroyed when skein-sim's netlink socket closes (`HWSIM_ATTR_DESTROY_RADIO_ON_CLOSE`), so a teardown, a
     failed setup and a killed run all leave no radios.
5. **One command holds a run:** `skein-sim run <scenario> [--nodes N]`.
   - **Lock:** one run per simhost (`/run/skein-sim/lock`); the kernel releases it when the process ends.
   - **Leftovers:** it first removes the namespaces an earlier, killed run left (`skein-*`); `skein-sim clean` does
     this alone.
   - **Setup:** node by node in ID order: its namespaces, its radios moved into its namespace, its EUD link. A setup
     that fails removes what it built.
   - **Hold:** for the scenario's `duration_s`, or until SIGINT or SIGTERM. The signal handlers are installed before
     setup, so a signal during setup ends the hold at once.
   - **Teardown:** the radios, then the namespaces in reverse; a failed step does not stop the others.
6. **rust-netlink instead of `neli`:**
   - `rtnetlink` for links;
   - `genetlink` + `netlink-packet-generic` for hwsim and nl80211, with skein-sim's own messages: hwsim's
     `NEW_RADIO` and nl80211's `SET_WIPHY_NETNS`;
   - named namespaces made as iproute2 makes them, with `nix`, by a thread that ends once the namespace is mounted.

## Why
- **Split:** AGENTS.md's one-day rule. After S2.02a the other two parts are independent.
- **Addresses:** the 04 §9 MAC already encodes the node and the band, and `skein-common` decodes it. Names would be a
  second convention.
- **Radios die with the socket:** hwsim deletes a radio only from the namespace it is in (`hwsim_del_radio_nl`
  compares the requester's namespace). A deleted namespace returns its radios to simhost later, from a workqueue.
  Tying the radios to the socket destroys them wherever they are, at once, and also when skein-sim is killed
  (`remove_user_radios` on `NETLINK_URELEASE`).
- **One run:** wmediumd has one socket per simhost (08 §2.3), and radio names are global to the kernel.
- **rust-netlink:**
  - it is tokio-native, and rtnetlink makes a veth pair with each end in its namespace in one request;
  - genetlink resolves family IDs;
  - it is one family of crates sharing one `netlink-packet-core`, while `neli` would be a second stack beside it,
    and its routing side would have us write the veth peer's nested attributes;
  - no crate covers hwsim, and its messages are small enough to check against bytes written from the kernel's
    headers.
- **Own namespace code:** rtnetlink's `NetworkNamespace::add` forks inside an async function, in a multi-threaded
  process, and the child allocates. `unshare` on a thread of the runtime's pool would leave that thread in the node's
  namespace, so a thread made for it does the work.
- **Measured** (VM test `sim-testbed`, 2026-12-20):
  - the first radio's ID is 0, so `NEW_RADIO`'s acknowledgement is a plain ack, which netlink-proto drops unless told
    to forward acks;
  - a veth end cannot be brought up while its pair is being made (`veth_open`: `ENOTCONN`), and moving a device into
    a namespace closes it. So the EUD's end is brought up afterwards, over a netlink socket made in its namespace.

## Rejected alternatives
- **`neli`, as ADR-090 named:** see above.
- **`neli` for hwsim, `ip` and `iw` for the rest** (Mininet-WiFi's way): the least code, but errors come back as
  command output, and S2.09 sets link states at run time.
- **Radio names as the band's mark:** a second convention beside 04 §9.
- **`up` and `down` commands:** radios could not die with the socket of a process that exits, and the state would have
  to be kept on disk.
- **Deleting radios one by one:** `DEL_RADIO` does not reach a radio in another namespace.
- **rtnetlink's `NetworkNamespace`:** it forks in a multi-threaded process.

## Consequences
- **Code:** `skein_sim::testbed` (plan, ports, lifecycle, the generic netlink, rtnetlink and namespace adapters, lock,
  session); `skein-sim run` and `skein-sim clean`.
- **Tests:**
  - unit tests on fakes, including a failure at every setup step, undone;
  - message bytes checked against the kernel's headers;
  - the VM test `sim-testbed`.
- **New crates** (ADR-081 vetting in the PR): `tokio`, `futures`, `tracing`, `tracing-subscriber`, `genetlink`,
  `netlink-packet-core`, `netlink-packet-generic`, `rtnetlink`, `nix`.
- **Later parts:** S2.02b writes wmediumd's configuration and starts the unit before the radios. S2.02c starts each
  node's container in its namespace (`NETWORK_NAMESPACE_PATH=/run/netns/skein-<N>`).
- **Docs:** 08 §2.1; 07 §6.2/§6.3; 12 §5; ADR-090 marked.
