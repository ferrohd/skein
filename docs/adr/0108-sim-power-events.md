# ADR-108 A node's power on the simulator's testbed: off the air and cleared, built and booted again, one turn per node **[Amended by ADR-109: item 9, fixed]**

- **Status:** Accepted
- **Date:** 2026-12-22
- **Amends / supersedes:** ADR-093 (a node's radios die with a socket of its own); ADR-097 item 3 (machined's
  `KillMachine`, systemd's `ResetFailedUnit`); ADR-098 item 9 (`node_down`, `crash`, `reboot`); ADR-107 item 1
  (power events played); 08 §2.1, §2.2, §2.3, §2.4, §4; 12 §5 (S2.09b)
- **Issue / PR:** #273 (S2.09b)

## Decision
Owner decisions while planning S2.09b, and what the VM test `sim-power` showed.
1. **A node that is off is off the air:** every link to and from its radios is cut (−10 dB, ADR-107) in wmediumd until
   it is on again. wmediumd decides a frame's acknowledgement from its link alone, whatever radio receives it, so a
   link left up to a radio that is gone, or has no interface yet, would acknowledge frames nobody received.
2. **A power-off leaves the node's namespace as the setup made it:**
   - **Off the air at once:** its links cut, and its EUD port (`usb0`) down, so its EUD loses its carrier, as from a
     USB device that lost power.
   - **Cleared:** its radios destroyed, and every interface but the loopback and the EUD port removed (`bat0`, `br0`,
     …). This takes about 2.5 s (VM test `sim-power`, 2026-12-22), so a crash's kill does not wait for it.
3. **A power-on is the setup's steps for one node:** its radios made again on simhost's namespace and moved into its
   own (their `card_max` is not read again: the regdb does not change during a run), then its container booted, then
   its links set again.
   - **Links after the boot, not before** (amends what the plan said): during the boot its radios have no interface,
     and its peers, which count it as one for up to `mesh_max_inactivity` (30 s), would get wmediumd's
     acknowledgements. At t = 0 no node has peers yet, so the setup's links stay set before the boot (ADR-105).
   - **Its next boot finds what its first found:** fresh radios, no interfaces, its EUD port down.
4. **The events:**
   - **`crash`:** off at once; then every process in its container killed; then cleared.
   - **`node_down`:** its container shut down (its system's own shutdown, its goodbyes on the air); then off and
     cleared.
   - **`node_up`:** built, booted, on.
   - **`reboot`:** `node_down`, then `node_up`.
5. **A crash kills the container's init, not its supervisor:** `SIGKILL` to the machine's leader through machined
   (`KillMachine`, whom `leader`, as `machinectl kill`). The kernel then kills every other process of its PID
   namespace, and systemd-nspawn exits on its own. Killing nspawn too (`KillUnit`, whom `all`) left its runtime
   directory, and the next boot refused to start ("Mount point …/unix-export exists already", `sim-power`,
   2026-12-22).
   - **Then the unit is stopped:** the template restarts a container that fails (`Restart=on-failure`), and the stop
     cancels that restart.
   - **Then its failed state is reset** (`ResetFailedUnit`), so its start rate limit never refuses the next boot.
6. **A node's radios die with a socket of its own** (amends ADR-093, "radios die with the socket"). hwsim destroys a
   released socket's radios wherever they are (`remove_user_radios`), but deletes a radio by name only from the
   namespace it is in (`hwsim_del_radio_nl`). With one socket per node, a power-off closes its node's; the teardown
   closes them all, and so does the kernel if skein-sim dies.
7. **A node's events take their turn:** its power events and its `radar` each start once its previous one is done,
   as its radio detects radar only once booted. Link, jammer, EUD and uplink events, and other nodes' events, are not
   held up: container jobs run while the play goes on. A held event logs how late it started.
8. **Each power event is logged once done:** with the run's time (`t_s`), how late it started (`late_ms`), how long it
   took (`took_ms`), and when its node went off and came back on the air (`off_s`, `on_s`). Those two are the moments
   reroute measurements need: for `node_down` the cut comes after the shutdown. A power event that fails ends the run
   (`RunError::Play`).
9. **The kernel shares DFS state across the nodes** (owner decision: documented now, fixed in #275). cfg80211 shares a
   DFS channel's state among every wiphy of the kernel in the same DFS region, whatever network namespace it is in
   (`net/wireless/reg.c`: `wiphy_all_share_dfs_chan_state`, `regulatory_propagate_dfs_state`). In simhost:
   - **a node's new radio inherits the channel's state:** node 7's `mesh5` joined without a CAC after its `node_up`
     (`sim-power` pins this);
   - **a radar on one node reaches every node:** node 1's wpa_supplicant logged S2.09a's radar on node 4 and moved
     too (`sim-events`, 2026-12-21);
   - **one node's CAC ends the others'.**

   #275 (needs-decision, risk:high) proposes a cfg80211 patch that keeps DFS state per network namespace; until then
   T24's whole-mesh move and a rebooted node's CAC cannot be tested in sim.

## Why
- **Off the air through the medium:** the radio vanishing is not enough, as wmediumd's acknowledgements show; and
  the medium is what every other node hears.
- **Cleared namespace:** on hardware a power cycle loses the kernel's state. Without it the node's next boot would
  find its last boot's `bat0` and `br0`, and while it is off its EUD would keep a carrier and its `br0` would answer
  its EUD.
- **New radios:** a new wiphy, as after a driver load, with no interface left from before. Its DFS state would be
  new too, but for item 9.
- **The crash's order:** the outside sees a power loss at once; the cleanup is the simulator's, not the node's.
- **Turns per node:** a radar during a boot would hit a radio without a mesh, or one being made; a `node_up` during a
  shutdown would race it.

## Rejected alternatives
- **The namespace left as it is,** the node's boot clearing it (ADR-100's static mesh does): its EUD would keep a
  carrier, and radiod would have to clear a state no hardware boot sees.
- **Radios kept across a power-off:** their interfaces and DFS state would outlive the node.
- **`HWSIM_CMD_DEL_RADIO` from a socket made inside the node's namespace:** works, but needs a thread per call in the
  namespace, where the per-node socket uses the path the teardown already relies on.
- **`KillUnit` on every process:** see item 5.
- **Links set again before the boot:** see item 3.
- **Every event in timeline order, one at a time:** a 10-s boot would hold up every later event.
- **Each event at its time regardless:** a `node_up` during a reboot's shutdown would race it.

## Consequences
- **Code:**
  - `testbed::events`: the steps of a power event, a turn per node, container jobs running with the play;
  - `Radios::destroy`, `Genl`'s socket per node;
  - `Containers::shut_down` and `crash`;
  - `Units::kill_container` (machined) and `reset_failed`;
  - `Links::clear_node`;
  - `LinkUpdates::power_off` and `power_on`;
  - `RunError::NotYet` gone.
- **Tests:**
  - **Unit, on a paused clock:**
    - each event's calls in order, and the cut's moment (at the event for a crash, after the shutdown for a
      `node_down`);
    - links set again after the boot, with the budget's SNRs;
    - turns per node, and other nodes and link events not held up;
    - a failed boot ending the run;
    - a run ending during a boot still removing every part of its testbed;
    - an off node's links staying cut whatever link events say;
    - the crash's kill, stop and reset;
    - a socket per node.
  - **VM `sim-power`:**
    - a crashed container killed and left down, its namespace empty;
    - new wiphys after a `node_up`, and its `mesh5` joining without a CAC (item 9);
    - a clean `node_down`, with the EUD's carrier lost and back;
    - a reboot's new instance;
    - neighbours reaching the node again after its boot (about 33 s: batman's 30-s reset protection drops a node's
      broadcasts while its sequence numbers start over).
- **Docs:** 08 §2.1, §2.2, §2.3, §2.4, §4; 12 (S2.09b); ADR-093, ADR-097, ADR-098 and ADR-107 marked.
