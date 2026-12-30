# ADR-181 In-process tests of several daemon cores on virtual time **[Amended by ADR-188: item 4, no layer rule asks for the harness crate]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends 08 §1 (test levels) and AGENTS.md *Test levels*
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01c (decision); item 4's medium S4.05a; stage 2 S4.05b

## Decision
Owner decision of 2026-12-30 (the staged plan).
1. **A test level beside the VM and simulator tests, never instead of them** (AGENTS.md: networked behaviour needs a
   VM or sim test): several cores run in one test process on virtual time, joined by a model of the medium.
2. **Stage 0** (ADR-175): cores pure, time and seeds injected, clock reads checked by clippy.
3. **Stage 1:** recorded inputs replayed into one core in its unit tests: transcripts recorded on the testbed and later
   on hardware; linkd's samples from the simulator's `stations.csv` and `neighbours.csv` (sampled at 1 Hz, while
   linkd samples faster; the replay says so).
4. **Stage 2** (S4.05b): N gossip cores, an event queue `(at, seq, node, input)`, a seeded stream per node and per
   link, and a medium that S4.05a picks: a connectivity schedule each test states (who hears whom, when), in
   skein-gossip-core's tests; or skein-sim-model's scenarios through a harness crate `skein-dst` (layer 2, pure,
   listed; ADR-176 lets no layer-1 crate depend on another), where a direction whose `Outcome` is `Cut` or
   `OtherChannel` carries nothing and a rule decided with the choice says what the other outcomes (`Budget`,
   `TxPowerAtRunTime`, `NotFinite`) deliver and with what delay (docs/plan has none). Further losses are injected by each test explicitly. Invariants are checked after
   every step; the properties of T16 and of stale/expire. `skein-dst` exists at the latest when a second core uses it
   (pttd's floor control, cotd).
5. **Seeds:** fixed in `nix flake check`, random locally; a failing seed becomes a named case, as proptest's
   regressions (AGENTS.md).
6. **Stage 3** (a model of the kernel and wpa_supplicant for radiod) only on evidence (testbed failures that cannot be
   reproduced, or CAC and non-occupancy timers that make scenarios too slow), through a Decide row of its own; then
   contract tests run the same steps against the model and a VM.

## Why
- The testbed runs CAC (60 s), the non-occupancy period (30 min, 05 §3.4) and gossip's stale and expiry intervals
  (07 §7.5) in real time (08 §2.2); in-process they take milliseconds, over thousands of seeds per run.
- Interleavings at exact instants (radar at the end of CAC, a duplicate just past the replay window, a partition that
  heals at the expiry boundary) are rare on the testbed and reproducible here.
- Cheap once the cores are pure: ordinary nextest tests, no runtime, no `--cfg` builds.

## Rejected alternatives
- **turmoil:** IP sockets only (no 802.11s, batman-adv or netlink); full determinism needed `tokio_unstable` and libc
  overrides elsewhere.
- **madsim:** a second build of the whole graph with patched crates.
- **No in-process level:** minute-long timers stay real-time-only.
- **Replacing the testbed:** the kernel path is what the simulator is for (ADR-090, ADR-049).

## Consequences
- 08 §1 and AGENTS.md *Test levels*; S4.05a, S4.05b; rows for pttd and cotd with A1–A2.
