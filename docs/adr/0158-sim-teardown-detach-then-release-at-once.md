# ADR-158 skein-sim's teardown: every node's interfaces out of their masters, then every node's radios released at once, then the namespaces

- **Status:** Accepted
- **Date:** 2026-12-26
- **Amends / supersedes:** amends ADR-093 item 5 and ADR-098 item 4 (the teardown's steps); 08 §2.1
- **Issue / PR:** #540; #543 (the power-off's detach), #544 (the teardown)

## Decision
Owner decisions of 2026-12-26 on #540.
1. **The teardown,** the removal at a run's end and of what a failed setup built (`lifecycle.rs`, `remove`), goes in
   this order. A step that fails does not stop the others, and each failure is reported (ADR-093 item 5, ADR-098
   item 4):
   1. every node's container stopped and its files removed, all at once (as before, ADR-098 item 4);
   2. **every node's interfaces out of their masters,** node by node: each link of a node's namespace that has a
      master leaves it (`LinkEvents::detach_node`), as a power-off's clear does first since #540. So the radios'
      mesh interfaces leave `bat0`;
   3. **every node's radios released at once:** `Genl::destroy_all` closes every node's hwsim socket concurrently,
      each releasing its last descriptor on a blocking thread (#539). It returns only once every release has ended,
      a cut clear's (`Genl::cut`) included;
   4. the namespaces, in reverse, then the medium (as before).
2. **ADR-093's guarantees stay:**
   - a node's radios die with its socket (item 4);
   - they are gone before the namespaces go, and while the run holds its lock (item 5);
   - a killed run's radios die with it, as the kernel closes its sockets.

## Why
- **What held each release** (#540; kprobes on batman-adv and the kernel's netdev events, VM test `sim-power`,
  2026-12-26): a radio released while its interface is still a hard interface of `bat0` waits ~1.3 s.
  - batman-adv's `NETDEV_UNREGISTER` handler drops the interface from its wifi cache, then unlinks it from `bat0`.
  - The unlink's `NETDEV_CHANGEUPPER` puts it back in the cache, with a reference.
  - batman-adv drops that reference only when the kernel repeats the unregistration a second later
    (`batadv_hard_if_event`, `batadv_wifi_net_device_update`; `netdev_wait_allrefs_any`).
- **The teardown met it for every node:** a stopped container leaves its interfaces in `bat0` (the static mesh,
  ADR-100, has no stop action). Each node's release took 2.64–2.71 s, one node after another: ~8 s for 3 nodes, and
  ~53 s for 20 (S2.15's scale).
- **Out of `bat0` first,** a node's radios went in 55–66 ms (#540, the interfaces taken out by `nomaster`, as
  `detach_node` takes them).
- **At once,** the releases overlap: the kernel drops rtnl before it waits for a device's last references
  (`netdev_run_todo`). Three releases at once took 2718 ms, against ~8 s one after another, still in `bat0` (#540).
- **With both,** the teardown of `sim-power`'s three nodes, from skein-sim's "removing the testbed" to "testbed
  down", took 0.68 s, against 8.57 s one node after another, still in `bat0`, and 3.31 s at once without the detach
  (VM test `sim-power`, 2026-12-26).

## Rejected alternatives
- **The releases at once, without the detach:** ~2.7 s however many nodes.
- **The detach, then the releases one after another:** tens of milliseconds per node, growing with the run.
- **The namespaces first, their interfaces with them:** a deleted namespace returns its radios to simhost later,
  from a workqueue (ADR-093, *Why*), so the radios must go first.
- **A patch to batman-adv's order:** kernel code, risk:high and GPL-2.0-only. A report for its maintainers is
  drafted instead (owner's decision on #540).

## Consequences
- **Code:**
  - `lifecycle.rs`: `remove` detaches every node before the radios; `Removal::Detach`, labelled `detach-node`;
  - `genl.rs`: `destroy_all` closes every socket at once.
- **Tests:**
  - unit: the teardown's order (every node detached, then the radios, then the namespaces); a detach that fails is
    reported and the teardown goes on; every node's socket released at once;
  - VM: `sim-testbed` (no radios after the teardown; the next run from fresh radios), `sim-power`.
- **Docs:** ADR-093 and ADR-098 marked; 08 §2.1; `lifecycle.rs`'s module doc and `Up::down`.
