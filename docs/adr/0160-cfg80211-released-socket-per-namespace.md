# ADR-160 Skein's cfg80211 acts on a released netlink socket only in its own network namespace, until the kernel has the fix

- **Status:** Accepted
- **Date:** 2026-12-26
- **Amends / supersedes:** ADR-109 items 1 and 2 (a third patch in Skein's cfg80211, sent upstream); ADR-082 item 2
  (the series bump's N17 re-checks look for the fix upstream); 04 §3; 07 §5.1, §5.2; 08 §2.2, §4; 10 N17. risk:high
- **Issue / PR:** #563 (found while running `sim-reboot` for #562); #278 (the same cause); #568 (upstream)

## Decision
Owner decision on #563 (2026-12-26): a cfg80211 patch, this ADR and a CI check; the fix is drafted for upstream.
1. **The patch** (GPL-2.0-only, kernel code, `risk:high`):
   `nix/pkgs/cfg80211/patches/0003-wifi-nl80211-match-a-released-socket-only-in-its-network-namespace.patch`.
   - **What it changes:** `nl80211_netlink_notify()` (`net/wireless/nl80211.c`) handles the release of a generic
     netlink socket (`NETLINK_URELEASE`). It now skips every wiphy whose network namespace is not the socket's
     (`!net_eq(wiphy_net(&rdev->wiphy), notify->net)`).
   - **What that covers:** everything the function matches by the socket's port ID is per wiphy or per interface:
     - the frame registrations, and with them the critical protocol and the unexpected-frame reports
       (`cfg80211_mlme_unregister_socket`);
     - the interface owner (`owner_nlportid`, which destroys the interface);
     - the connection owner (`conn_owner_nlportid`, which disconnects a station, IBSS, AP or mesh point:
       `cfg80211_autodisconnect_wk`);
     - scheduled scans, peer measurements and beacon registrations.
   - **The regulatory indoor setting:** its owner (`reg_is_indoor_portid`, `net/wireless/reg.c`) is kept by the
     namespace's cookie and the port ID. A release clears the setting only when both match. This is how netlink keys
     its own sockets (`netlink_compare`, `net/netlink/af_netlink.c`). Who may set it does not change.
   - **Size and style:** 19 lines added, 8 removed, in `nl80211.c`, `reg.c` and `reg.h`, in Linux's style.
     `checkpatch.pl --strict` against 7.3.9 warns only that it cannot find the two `Fixes:` commits, as the tree it
     ran in has no history.
2. **In Skein's cfg80211** (ADR-109): applied after 0001 and 0002, without fuzz. So Skein nodes, simhost and every VM
   test that boots linux-skein get it.
3. **Sent upstream by the owner**, as a two-patch series for linux-wireless (`[PATCH wireless 1/2]` and `2/2`, to
   Johannes Berg). 1/2 is the `nl80211_netlink_notify()` change, 2/2 the indoor setting's owner; together they are
   0003.
   - **The commits that introduced it:** `Fixes: 026331c4d9b5` ("cfg80211/mac80211: allow registering for and sending
     action frames", 2010), which added the notifier, and `Fixes: 050507536026` ("cfg80211: Add API to change the
     indoor regulatory setting", 2015). Both carry `Cc: stable@vger.kernel.org`.
   - **Where it applies:** to wireless.git `main` (2026-12-26), which has the same bug.
   - **Invited by the maintainer:** in 2025-11, on hwsim's fix of the same bug for `destroy_on_close` radios, the
     maintainer pointed at `nl80211_netlink_notify()` and welcomed a patch that skips the wiphys of other
     namespaces. None was sent.
4. **Dropped once the booted kernel has the fix.** A kernel that already has the same change fails the build, as the
   patch no longer applies. A different fix may still let it apply, so the series bump's N17 re-checks look for it
   upstream (ADR-082 item 2), and so does each point release that touches `net/wireless/nl80211.c` or `reg.c`.
5. **The CI check:** the VM test `wpa-supplicant` binds generic netlink sockets to the port IDs of node A's `mesh24`
   wpa_supplicant in node B's namespace and closes them (`nix/tests/vm/netlink_release.py`). It then checks that A's
   `mesh24` keeps its carrier, its channel, its peer and its pings.

## Why
- **The bug is in stock cfg80211, and simhost's layout makes it bite.**
  - **Port IDs are per namespace:** a netlink port ID is unique only within a network namespace, but
    `nl80211_netlink_notify()` matches a released socket by its port ID on every wiphy of every namespace. The
    notification carries the socket's namespace (`struct netlink_notify`), and the function never reads it.
  - **simhost's nodes collide:** simhost runs every node in one kernel, a namespace and a container each (ADR-090,
    ADR-098). The containers boot the same system, so their wpa_supplicants often get the same PID.
  - **libnl turns that into equal ports:** libnl 3.12 gives a socket the port `pid + (n << 22)`, with `n` from an
    index seeded by the time in seconds (`generate_local_port`). Two supplicants with the same PID that start in
    the same second therefore get the same port IDs.
  - **The result:** when one node's supplicant exits (a power event, ADR-108), another node's interface whose
    owner socket has the same port ID is taken down.
- **What it did in the simulator** (`sim-reboot`, 2026-12-26):
  - **The failing run:** node 1's `mesh24` supplicant and node 4's first `mesh5` supplicant were both PID 452,
    started 0.3 s apart in the same second. Node 4's reboot stopped that supplicant at 100.1 s. Node 1's `mesh24`
    lost its carrier at 101.08 s and left its mesh (`cfg80211_leave_mesh`). Its supplicant was not told, so it never
    joined again, and every later cycle failed on `mesh24`.
  - **The control:** a run of the same code whose PIDs did not collide recovered in every cycle.
- **Reproduced at will:** in a third run, node 1's `mesh24` and node 4's `mesh5` supplicants held the same four port
  IDs (PID 461).
  - Binding a socket to an unused port in a new, empty namespace and closing it changed nothing.
  - Doing the same with the port of node 1's `mesh24` connection socket took that `mesh24` out of its mesh within
    3 s: no carrier, no stations, no channel, and the supplicant logged nothing.
  - In the VM test `wpa-supplicant` (the CI check), the same release took node A's `mesh24` out of its mesh
    without the patch, and changed nothing with it (2026-12-26).
- **#278 has the same cause.** A neighbour whose frame-registration socket alone matches stays in its mesh, but its
  supplicant no longer gets its peers' SAE and peering frames.
  - **Reproduced on demand** (`sim-reboot` with one reboot cycle, 2026-12-26): before node 4's reboot, only node 7's
    `mesh5` frame-registration socket (the supplicant's newest generic netlink socket) is released, from node 4's
    namespace.
  - **On stock cfg80211:** at node 4's reboot node 7 logged nothing of node 4, not even its CLOSE. Node 4's new
    instance logged `MESH-SAE-AUTH-FAILURE` for node 7 every 12–19 s and a new peer notification every 30 s, as in
    #278's `sim-power` CI run 51568351648.
  - **With the patch:** node 7 got the CLOSE and peered with node 4's new instance.
  - **#278's `mesh-3` case** (no new peer notification for the rebooted node on either band, empty station dumps) is
    the connection socket's case.
- **Not a regression, so no bisect:** whether a run fails depends on PIDs that change from run to run. #278's runs
  of 2026-12-24 had none collide; two of the three runs inspected on 2026-12-26 had.
- **A kernel patch, not a userspace workaround:**
  - The bug is cfg80211's.
  - The fix is one check, in the one function that handles releases, plus the indoor owner's namespace.
  - cfg80211 already sends to these sockets in the wiphy's namespace (`genlmsg_unicast(wiphy_net(…), …)`). A wiphy is
    reachable through nl80211 only from its own namespace, so whatever a socket owns there was set up from it.
  - Skein's cfg80211 already exists (ADR-109), so carrying the fix costs one patch and nothing in the build.
- **mac80211_hwsim has its own fix of the same bug** (in 7.3.9): it destroys a released socket's `destroy_on_close`
  radios only if they were made in the socket's namespace, which skein-sim relies on (ADR-108). cfg80211 had no such
  check.
- **Nothing changes on hardware:** a node runs its radios and supplicants in one namespace.

## Rejected alternatives
- **Distinct PID ranges per container** (`ns_last_pid` set early at boot): a sim-only hack around a kernel bug. It
  makes collisions rarer, not impossible, and it misses any other process that holds a generic netlink socket.
- **Kernel-assigned port IDs** (autobind): netlink tries the process's PID first (`netlink_autobind`), so containers
  collide the same way. It would also need a change in wpa_supplicant's libnl use.
- **Restarting a band whose carrier drops:** treats the symptom. It misses the case where only a supplicant's frame
  registrations are dropped, so the mesh stays up but deaf to its peers' SAE and peering frames (#278).
- **Keeping each owner's namespace with its port ID:** a larger patch, touching every owner field. The wiphy's
  namespace is where every owner registered, which is also where cfg80211 sends to it.
- **Restricting the indoor setting to `init_net`:** a policy change for every user. Keeping the owner by namespace
  fixes the collision without one.
- **One kernel per node** (a VM per node): ADR-109's reasons hold (memory and boot time at 20–50 nodes).

## Consequences
- **Nix:**
  - `nix/pkgs/cfg80211` applies 0003 after 0002.
  - The comments of the package, of the package scope and of `nixosModules.linux-skein` name the three patches.
- **Licence:** `REUSE.toml` already marks `nix/pkgs/cfg80211/patches/**` GPL-2.0-only; its comment names this ADR.
- **Tests:** the VM test `wpa-supplicant` gains the check of item 5 (`netlink_release.py`, with `python3Minimal` in
  its VM). Without the patch it fails: A's `mesh24` has no carrier after the release (2026-12-26).
- **Simulator:** a node's power event no longer takes a neighbour's band down, or leaves it deaf to its peers,
  whatever PIDs its supplicants get. #278's root cause is fixed with it.
- **Upstream:** the owner sends the series; #568 tracks the submission, the stable backports and the patch's
  removal.
- **Docs:**
  - 04 §3 (three patches in Skein's cfg80211);
  - 07 §5.1, §5.2; 08 §2.2, §4; 10 N17;
  - ADR-109 is marked.
