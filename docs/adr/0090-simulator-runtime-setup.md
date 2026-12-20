# ADR-090 The simulator sets up each scenario at run time **[Amended by ADR-093: netlink crates; ADR-096: wmediumd; ADR-098: containers]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-079 and ADR-085 in their consequences for S2.02 (a sim node's ID comes from its
  `node.toml`, not from its image); 07 §3/§4, 08 §2.1/§4; 12 §5 (S2.01–S2.04)
- **Issue / PR:** #27 (S2.01)

## Decision
Owner decision while planning S2.01.
1. **simhost knows no scenario.** It boots linux-skein with the pinned batman-adv and the patched mac80211_hwsim
   (`channels=1`), sets country IT, and provides the wmediumd unit and container support (`nixosModules.simhost`).
   - **Radios:** hwsim loads with `radios=0`. `skein.simhost.radios` makes radios at load, for VM tests that run
     without skein-sim.
   - **wmediumd:** the unit doesn't start at boot. It runs the configuration at `/run/wmediumd/wmediumd.cfg` and refuses
     to start without one.
2. **skein-sim sets up each scenario at run time:**
   - **Radios:** two per node, created over hwsim's generic netlink (`HWSIM_CMD_NEW_RADIO`), in simhost's network
     namespace, where wmediumd runs. A radio created after wmediumd registered still goes through it.
   - **Node namespaces:** each node's two phys and its EUD veth move into the node's network namespace before its
     container boots.
   - **Containers:** every node runs the one `sim-node` system, started from its store path (NixOS
     `container@<name>`: `SYSTEM_PATH`, `NETWORK_NAMESPACE_PATH`).
   - **Node settings:** each container has its own `/persist/skein/node.toml` with the node's settings (node ID,
     mounting and the rest of 08 §2.4), as a field node does (ADR-085 item 1).
   - **wmediumd:** skein-sim writes the configuration (stations: the 04 §9 MACs of the scenario's node IDs) and starts
     the unit.
   - **Teardown** removes the containers, namespaces and radios, so the next scenario starts from fresh radios.

## Why
- **The scenario decides the nodes.** Node IDs are arbitrary (08 §2.4: 1, 4, 7), and so is wmediumd's station list.
  Each node has its own mounting, antenna gains, gateway and EUD. Events start and stop nodes mid-run (`node_down`,
  `reboot`, `crash`; S2.09), so container control at run time is needed anyway.
- **The field's own path.** One image with a per-node `node.toml` is how nodes are provisioned. The simulator then
  exercises the runtime configuration path the hardware uses (ADR-076, ADR-077), not a build-time shortcut.
- **Clean radio state.** DFS state lives in each wiphy: a completed CAC, the 30-minute non-occupancy after a radar
  event (08 §2.2). Radios reused across scenarios would carry it into the next run.
- **Radios present at boot.** On hardware the radios exist before the node's services start. Phys moved in by PID after
  the container starts (08 §2.1 before) race the node's boot.
- **One simhost for every scenario:** no rebuild and no reboot between scenarios of different sizes, as in a nightly run
  of the scenario library.
- **State of the art.** hostap's hwsim tests create radios per test over netlink. Mininet-WiFi loads hwsim with
  `radios=0`, creates each node's radios, and starts wmediumd with a generated configuration. Kernel 7.3.9 accepts a
  name, a MAC, a channel count and "destroy on close" per radio.

## Rejected alternatives
- **Build time, as 08 §2.1 and S2.01–S2.03 said** (`radios=2N`, one container per node in Nix with
  `settings.node.id`, a Nix-generated wmediumd configuration): a rebuild and a reboot per scenario, Nix reading the
  scenario file, and radios that keep their state.
- **Boot-time radios for the largest scenario, assigned per run:** no rebuild, but the radios keep their DFS and
  channel state, and their names and MACs are fixed by load order.
- **Phys moved by PID after the container starts:** races the node's boot.

## Consequences
- **S2.01:** `nixosModules.simhost`, `nixosConfigurations.simhost` (a QEMU VM, sized later by S2.15/S2.17) and the VM
  test `simhost`, which stands in for skein-sim: radios at load, a configuration written for wmediumd, a container
  started from a system path.
- **S2.02 becomes skein-sim's testbed layer** and follows S2.05 (the crate and the scenario types): radios over netlink
  (`neli`, 07 §6.1), namespaces, EUD veths, containers, `node.toml`, the wmediumd configuration (#211: grouping of
  stations into media) and the teardown.
- **S2.03** runs the temporary static mesh in the `sim-node` system, configured from `node.toml`. **S2.04**'s `mesh-3`
  runs skein-sim on a three-node scenario.
- **ADR-079, ADR-085:** sim containers are no longer images built for one node. S2.02 writes each node's `node.toml`,
  with the node ID, instead of setting `settings.node.id` per container.
- **Measured in S2.01:** a NixOS container started from a system path finishes booting in 2.5 s once DHCP is off.
  `sim-node` still enables dhcpcd (`networking.useDHCP`), which holds a container's boot for 30 s; S2.02/S2.03 handle it.
- **Docs:** 07 §3/§4, 08 §2.1/§4, 12 (S2.01–S2.04); ADR-079 and ADR-085 are marked.
