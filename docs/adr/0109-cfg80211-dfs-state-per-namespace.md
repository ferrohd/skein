# ADR-109 Skein's cfg80211 shares DFS state only within a network namespace, out of tree with linux-skein **[Amended by ADR-131: items 1, 2 and 4, a second patch, sent upstream]** **[Amended by ADR-160: items 1 and 2, a third patch]** **[Amended by ADR-170: item 1, its callers hold `cfg80211_mutex` on 7.4]**

- **Status:** Accepted
- **Date:** 2026-12-22
- **Amends / supersedes:** ADR-082 items 1 and 2 (an out-of-tree cfg80211 beside the stock kernel; the series bump
  re-checks its patch); ADR-108 item 9 (fixed); 07 §5.1, §5.2; 08 §2.2, §4; 10 N17; 12 §5 (new task S2.21; S2.14).
  risk:high
- **Issue / PR:** #275 (S2.21)

## Decision
Owner decisions on #275 (option 1, a cfg80211 patch; option 3, a documented sim limit, only had the patch proved too
hard) and while planning S2.21.
1. **The patch** (GPL-2.0-only, kernel code, `risk:high`):
   `nix/pkgs/cfg80211/patches/0001-wifi-cfg80211-share-DFS-state-only-within-a-network-namespace.patch`.
   - **What it changes:** `reg_dfs_domain_same()` (`net/wireless/reg.c`) also requires both wiphys to be in the same
     network namespace. Wiphys in different namespaces are separate DFS domains.
   - **Where that applies:** every path that shares DFS state between wiphys checks this function:
     - a new wiphy copies the others' channel states (`wiphy_all_share_dfs_chan_state`);
     - a finished CAC, a radar, the end of a non-occupancy period and a pre-CAC expiry set the state on the other
       wiphys, end their CAC and send them the event (`regulatory_propagate_dfs_state`);
     - a pre-CAC expiry counts the wiphys that operate on the channel (`cfg80211_any_wiphy_oper_chan`).
   - **Locking:** the callers hold the RTNL, under which a wiphy changes namespace.
   - **Style:** written in Linux's style, `checkpatch.pl --strict` clean against 7.3.9.
2. **Out of tree, with linux-skein** (owner decision).
   - **The build:** `nix/pkgs/cfg80211` builds `cfg80211.ko` from the booted kernel's own `net/wireless` source,
     with the patch applied without fuzz.
   - **Install:** to `updates/`, which shadows the in-tree module, as batman-adv does (ADR-082 item 4).
   - **Where it loads:** `nixosModules.linux-skein` adds it wherever `skein.kernel.enable` is set. So Skein nodes,
     simhost and every VM test that boots linux-skein run the same cfg80211.
   - **The kernel stays stock.** mac80211 and the radio drivers load the module as their dependency. It has the
     in-tree module's exports and regdb certificates, and the kernel taints it `O`, as it does batman-adv.
3. **Nothing changes for a node's own radios:** they share one namespace, so they share DFS state as before. That holds
   on hardware and for a sim node's two radios alike.
4. **Not offered to Linux for now** (owner decision; tracked in #277). The patch is ready to send.
5. **Tracked as task S2.21** (12 §5), from this ADR. S2.14 depends on it: its `dfs-radar` scenario needs a radar that
   stays on its node.

## Why
- **simhost runs every node in one kernel, one namespace per node (ADR-090), so stock cfg80211 made DFS state shared
  across nodes** (ADR-108 item 9):
  - a radar on node 4 reached node 1, whose wpa_supplicant moved on its own (`sim-events`, 2026-12-21);
  - node 7's new `mesh5` joined without a CAC after its `node_up`, because nodes 1 and 4 held the channel available
    (`sim-power`, 2026-12-22);
  - the first node to finish its CAC ended the others' (`cfg80211_check_and_end_cac`).

  T24's whole-mesh move, a rebooted node's CAC and the `dfs-radar` scenario could not be tested in sim.
- **The fix is one condition.** Every cross-wiphy DFS path goes through one helper, so the patch adds one check and
  its documentation: 15 lines in `reg.c` and `reg.h`. That is far from "too hard", so option 1 stands.
- **Out of tree, not our own kernel build:** ADR-082's argument still holds. A kernel build would take hours per
  update on a 4-vCPU runner and about 0.9 GiB of Cachix per kernel per architecture. The module builds from the
  kernel's source as hwsim does (ADR-088): in 26 s, at 3.2 MiB (32 threads, 2026-12-22).
- **The module loads beside the stock kernel:** the stock 7.3.9 configuration has `CFG80211=m`, `MODVERSIONS` off and
  `MODULE_SIG_FORCE` off, the conditions under which batman-adv and hwsim load. Compared with the in-tree module
  (7.3.9): the same 181 exports, the same vermagic, the same dependency (`rfkill`) and the regdb certificates built
  in. The VM test `kernel` runs its signed-regdb and IT checks on it.
- **With linux-skein, not simhost alone:** cfg80211 enforces the regulatory rules. The simulator and the nodes should
  run the same one, and the VM tests of the regdb should test the module the nodes load.

## Rejected alternatives
- **Our own kernel build with the patch** (`kernelPatches`): ADR-082's cost, for a 15-line change to one module.
- **The module for simhost alone**, as hwsim (ADR-088): the simulator's cfg80211 would differ from the nodes' in the
  module that enforces the regulatory rules.
- **Accepting the gap and testing on the bench** (option 3): T24's whole-mesh move and a rebooted node's CAC would be
  bench-only. That was the fallback only if the patch proved too hard, which it did not.
- **An opt-in per wiphy** (a flag that hwsim sets): a larger patch, touching cfg80211's API and hwsim, for no case
  Skein has. It may be the form upstream wants (#277).
- **One kernel per node** (a VM per node): too much memory and boot time at 20–50 nodes (S2.15).

## Consequences
- **Nix:**
  - New: `nix/pkgs/cfg80211`, as `cfg80211For` in the package scope, `packages.<system>.cfg80211` and
    `checks.<system>.cfg80211`.
  - `nixosModules.linux-skein` adds the module to `boot.extraModulePackages`.
  - A kernel bump rebuilds it from the new source. The patch applies without fuzz, so a change to its context in
    `reg.c` or `reg.h` fails the build. The series bump's N17 re-checks include it (ADR-082 item 2).
- **Licence:** `REUSE.toml` marks the patch GPL-2.0-only, like the files it changes.
- **Each node runs its own CAC.** In the simulator, a node whose `mesh5` starts later now joins later by that gap.
  Before, the first CAC to finish ended every other node's.
- **A node that is on again is back on `mesh5` only after its CAC,** about 65 s after it boots, since its radios are
  new (ADR-108).
  - **The effect on routing:** until then, a neighbour whose best route to the node went over `mesh5` keeps that dead
    route. Stock batman V leaves a router only for an OGM 5 sequence numbers newer (04 §2.1,
    `batadv_v_ogm_route_update`), and the node's restarted numbers are older. The neighbour's pings fail until
    `mesh5` is back. Seen in `sim-power`, 2026-12-22: node 7 still routed to node 4 over `mesh5`, at its last
    throughput, 60 s after node 4's reboot.
  - **Why it showed only now:** with stock cfg80211 the new radio inherited the channel's state and rejoined at once.
  - **The fix is planned:** fast repair (S5, 04 §6) drops a dead router's comparison value to 0, so the next OGM over
    `mesh24` wins.
  - **The test:** `sim-power` waits for each power-on's `mesh5` before its reach check, and spaces its events for it.
- **Tests:**
  - **`kernel` and `simhost`:** the loaded cfg80211 is the one from `updates/`, tainted `O`.
  - **`wpa-supplicant`:** a radar on node A's `mesh5` makes the channel unavailable on A's other radio, while node B
    neither detects it nor has the channel marked unavailable. B may still follow A's channel switch over the air, as
    a mesh peer: in the first run it did, to channel 44.
  - **`sim-events`:** node 4's radar is not detected by node 1, whose wiphy keeps the channel available. Seen
    2026-12-22: node 4 moved to 100 and began a CAC there, while node 1 stayed on 132.
  - **`sim-power`:** after each power-on (`node_up` of 7 and of 1, the reboot of 4), the node's `mesh5` joins only
    after a CAC of its own; it pinned the opposite before.
- **Docs:** 07 §5.1/§5.2, 08 §2.2/§4, 10 N17, 12 §5; ADR-082 and ADR-108 are marked.
