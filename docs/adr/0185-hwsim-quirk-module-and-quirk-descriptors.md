# ADR-185 The hwsim quirk module: radar from the scenario, a reload refused with its reason; quirk descriptors in radiod's shell, shared at S4.09a **[Amended by ADR-211: items 3 and 4, a closed enum of const descriptors, `Unverified` where the plan gives no value, the card as `--card`, hwsim's assertions]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-063 (a quirk module for the simulator's radios); 07 §7.6
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.03a

## Decision
Owner decisions of 2026-12-30.
1. **Radar stays a scenario event,** played by skein-sim through hwsim's debugfs (`dfs_simulate_radar`, ADR-107). The
   hwsim quirk module has no radar injection; radiod sees radar as on hardware, as the kernel's radar event.
2. **A driver reload under hwsim is refused with its reason.** The hwsim module answers a reload with the outcome
   `radios-owned-by-simulator`: hwsim's radios belong to skein-sim's netlink socket and cannot be reloaded per node
   (ADR-093 item 4). radiod reports the outcome in `/status` and its metrics and does not count it toward the limit
   of three reloads in ten minutes (07 §8.1). T27's radio recovery is tested on the x86 RF bench and the conducted
   bench, as 08 §2.2 keeps firmware behaviour out of the simulator.
3. **Quirk descriptors are pure data:** the card's driver, its reload method, its hang patterns, the scope of its
   coverage class, its debugfs files.
   - From S3.03 they are a sealed module of radiod's shell.
   - S4.09a moves them into a crate of their own in layer 2 (ADR-176), read by radiod's and linkd's shells, which hand
     their cores plain inputs (a hang sign per band; the coverage-class scope in radiod's observed hardware).
   - The cores hold no driver data (ADR-175 item 6).
4. **The simulator's card is `hwsim`:** `skein.radios.wifi.card` gains the value `hwsim`, set by `platform/sim.nix`.
   It selects the hwsim module as any card selects its module (07 §7.6: "selected from the configured card").

## Why
- **Radar:** skein-sim already plays radar as scenario events (`sim-events`, `dfs-radar`). Injecting it through the
  quirk would need hwsim's debugfs in every node's container, where it shows every node's radios, and would make radar
  depend on radiod's API.
- **Reload:** hwsim deletes a radio only from the namespace it is in, and skein-sim's radios die with its socket
  (ADR-093 item 4), so a node cannot reload them. A channel from each node to the simulator would make the node's
  software speak the simulator's protocol, which ADR-100 rejected for the mesh configuration.
- **Descriptors:** AGENTS.md's second-consumer rule: radiod uses them from S3.03, linkd from S4.09. In skein-common
  they would put driver strings in layer 0, whose every edit rebuilds every crate (ADR-176).
- **Selection:** one rule, the configured card, as for hardware.

## Rejected alternatives
- **Radar through the quirk** (a radiod test hook writing `dfs_simulate_radar`): debugfs in every container, and
  radar dependent on radiod's API.
- **A reload as a radio power cycle requested from skein-sim:** a control channel from every node to the simulator.
- **A reload as the mesh interfaces down and up:** the wiphys keep their DFS state, so the reload's CAC may not run;
  not what a reload does.
- **The descriptors in skein-common's `radio` module:** driver data in layer 0. **A crate of their own from S3.03:**
  one consumer until S4.09.
- **The hwsim module detected from the radios:** a second selection rule beside the card.
- **A scenario event that power-cycles a node's radios:** not now (owner decision); it would be a row of its own.

## Consequences
- 07 §7.6: hwsim beside `mt7915e`, `mt7996e` and `ath12k`. ADR-063 marked.
- S3.03: the hwsim module and its refused reload, the descriptors as a sealed module of radiod's shell,
  `skein.radios.wifi.card = "hwsim"` from `platform/sim.nix` (the option's type gains the value, and its
  `nix/lib/pending.nix` row goes). S4.09a moves the descriptors; S4.09 reads them through it.
