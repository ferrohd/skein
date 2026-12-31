# ADR-195 Member targets: tables name a group's members by place or by the run's draw; chain-k and its comparison

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-092 item 2 (events and traffic name `[[nodes]]` only) and its "every size
  valid" rule; ADR-091 (groups get a `name`); ADR-101 item 5 (a purpose `draw` and a score); ADR-173 item 10
  (`sim-chain-k` replaces `sim-band-gain`); ADR-187 items 2 and 3 (a chain's sizes); 08 §2.2, §2.4, §2.5; 12 §5
- **Issue / PR:** #684 (S2.14b); follow-ups #762 (S2.14d, node-churn), #763 (S2.14e, partition-merge)

## Decision
Owner decisions on #684, 2026-12-31.
1. **S2.14b is the format and `chain-k`.** `node-churn` and `partition-merge` follow as S2.14d (#762) and S2.14e
   (#763), each with its VM evidence; `dense`'s CoT from every EUD (08 §2.5) comes with S2.14d.
2. **A group may have a `name`** (`[[groups]] name = "chain"`): lowercase words joined by hyphens, at most 255 bytes,
   as a scenario's name, unique in the file (`duplicate-group-name`). Only a named group's members can be named.
3. **A target is a node reference**, wherever a table names a node (an event's `node` and `nodes`, a flow's `from`,
   `to`, `node`, `source` and `talkers`, an assert's `node`, `sender`, `receiver` and `originator`):
   - `3`: a `[[nodes]]` entry, as before, never a group member's ID (`not-a-node`);
   - `{ group = "chain", member = "first" | "last" | k }`: the member at that place in ID order, which is the
     placement's order (a chain's `first` is its start); `k` counts from 0, as `skein-sim check` prints `chain #0`;
   - `{ group = "field", drawn = n }`: the member ranked n-th in the run's draw (item 4); one `n` is one node in every
     table of a run (a `crash` and its `node_up`), two are two;
   - `{ group = "field" }`: every member, in ID order, in a list of senders alone (`cot`, `geochat`, `broadcast`
     `from`; `ptt` `talkers`); where one node goes it is refused as the file is read.

   A `[[compare]]` table names `[[nodes]]` alone until a comparison needs a member.
4. **The draw ranks a group's members by highest random weight:** each node's score is its own `sim-rng-v1` stream's
   first two words, `score = word₁ · 2^32 + word₂`, under the purpose `draw` with the node's ID as its part (one byte,
   the key layout of `placement` and `mobility`, ADR-104). Members rank from the highest score, the lower ID first on
   a tie. `tools/link-budget-reference` implements it; its vectors are the golden ones (`checks.rust-fixtures`).
5. **Targets resolve in each run, and the default run's are checked when the file is read.** A scenario keeps its
   tables as written; each run resolves them against its own members, then checks them as before (the timeline, the
   flows, the asserts) against every node of the run, group members with their group's settings.
   - **At load**, the default run's: a group the scenario does not name (`not-a-group`), a place or rank beyond the
     group's members (`no-member`, `too-few-to-draw`), a member's ID as a node ID (`not-a-node`), and what the
     resolved nodes cannot do (two names of one member crashed twice, a link from a member to itself, a flow from a
     member without an EUD), each at its table's line. A node ID that is no node of the run is left to the table's
     own check, which reports it with the table's other problems, as before.
   - **Any other size** is resolved and checked when its run is built, and fails with `SizeError::Table`, naming the
     first table in file order and its problem, as ADR-104 item 5 does for walks. `checks.sim-scenarios` builds every
     scalable file at each of its sizes.
   - An event whose targets do not resolve is left out of the timeline's check, as a refused event is; a flow or an
     assert whose targets do not resolve leaves its part unchecked, since default names count every table.
6. **`skein-sim check` prints the members a run's tables name**, each with its node in that run (`targets:`, the
   events' tables first, then the flows', then the asserts'), and a named group's members as `chain #0`.
7. **`chain-k`** (`sim/scenarios/chain-k.toml`, and `chain-k-mesh24.toml`, `uas`, T2's baseline):
   - one group, 71 m apart eastwards, without shadowing; a TCP bulk flow from its `first` member's EUD to its
     `last`'s from 90 s to 150 s; asserted: no loops and `throughput_mbps med > 0` over 100–145 s (the chain carries);
   - **71 m:** the closest whole metre with no skip link on either band: 142 m is −80 dBm on `mesh24`, its threshold,
     where mac80211 makes no peer (ADR-187 item 5), and beyond `mesh5`'s 99 m; the neighbours stand at −71 dBm on
     `mesh24` and −76 dBm on `mesh5`;
   - **sizes:** 3 to 9 nodes (k = 2 to 8, 08 §2.5, ADR-091), 5 by default; `checks.sim-scenarios` loads it at each
     and pins that every node peers with its chain neighbours alone on each band it runs. No format key bounds the
     size; the nightly (S2.16) picks its own (9).
8. **`sim/comparisons/chain-k.toml`** compares the two variants (T2: `med` of `throughput_mbps` over 100–145 s,
   `ratio >= 1.5` against `mesh24`), recorded, not asserted (ADR-187 item 4); `mesh5` alone waits for #635. The
   experiment `sim-chain-k` runs it at `size` nodes (5 by default, 3 to 9), seeds 1 to 3, the variants taking turns,
   from the library's files (a copy per seed with its `seed` line changed), and replaces `sim-band-gain`.
   `checks.sim-scenarios` checks that every comparison's variants are library scenarios of the same sizes.

## Findings
- **The format before** (`skein-sim-model` at origin/main 7957632): groups had no name; events, flows and asserts
  were checked against the `[[nodes]]` before groups or a size were known, then copied unchanged into every run.
  Everything after the run (the testbed, the links, the verdicts, `check`, `events.csv`) reads the run's node IDs,
  so resolving in the run changes none of it.
- **State of the art:**
  - Jepsen and Chaos Mesh keep a target's description apart from the node it resolves to, and log the node; neither
    repeats its picks (Chaos Mesh draws with `crypto/rand`, LitmusChaos with unseeded `math/rand`). ns-3 and Shadow
    key a stream by a stable name, not by the order of draws: ns-3's streams, given out in order, shift when a model
    is added.
  - Highest random weight (rendezvous hashing) keeps a pick when members join, unless a newcomer outranks it; a
    shuffle of n changes every pick when n changes. Keyed by node ID, the variants of a seed draw the same members
    (ADR-173's common random numbers).
  - Mesh evaluations fail a chosen node on a schedule (Rhea et al. 2004, Seither et al. 2011), not by a session
    distribution, which suits P2P studies (Stutzbach and Rejaie 2006): S2.14d's schedule is written, its victims
    drawn.
  - Chains lose throughput with length: 1/3 to 1/4 of a hop's at length in theory (Li et al. 2001), 0.55 per hop
    for batman-adv on hardware (NASA, 2014). The sim's medium has one airtime per band and no spatial reuse within a
    band (08 §2.2, ADR-096): on one band each hop waits for every other; on two, batman-adv alternates the bands hop
    by hop (04 §5), each band carrying half the hops at its own rate.
- **chain-k at 5 nodes** (`sim-chain-k`, 2026-12-31, seeds 1–3): the dual band alternated `mesh5` and `mesh24` hop by
  hop and carried 14.1 to 14.6 Mb/s against `mesh24`'s 10.9 Mb/s, a ratio of 1.31 (90 % interval 1.26 to 1.37,
  Student's t, 3 pairs): below T2's 1.5, recorded. At 71 m the `mesh5` hops have 15 dB of SNR against `mesh24`'s 20,
  so the band that carries half the hops is the slower one; T2's verdict on hardware is S9.03's.

## Why
- **References, not IDs:** a scaling file names the node it means (a chain's far end follows `--nodes`), and a
  smaller run fails loudly instead of naming another node.
- **Default at load, others at build:** the file's own size is checked at its lines, as before; the sizes it scales
  to are the check's (`sim-scenarios`), as walks already are. A rule that every size be valid would refuse most
  scaling files or alias silently.
- **One function for every run:** the default run's tables are the run's, checked once, with the same resolution
  the other sizes get.
- **Highest random weight by node ID:** exact with the words `sim-rng-v1` already gives (no integer draw to
  specify), one key layout, picks that survive a size change where they can.
- **A comparison from the library's files:** `sim-band-gain`'s Nix-written chain and the library's would drift.

## Rejected alternatives
- **Every size valid by construction** (refusing a file whose targets could alias at some size): most scaling files
  would be refused.
- **Only fixed-count groups as targets:** the library's groups take the rest.
- **A seeded shuffle of the group:** every pick changes when the group grows; needs an integer draw in `sim-rng-v1`.
- **A draw per event, with replacement:** a `crash` and its `node_up` would need another way to name one node, and a
  draw could pick a node already down.
- **A churn process drawing times:** harder to review; the plan's spacing rules (#40) are a written schedule.
- **A size bound in the format** (`max_node_count`): the chain's comment and the check state its range.
- **Comparisons inside `sim-library`:** about 20 more minutes per run; the experiment of its own replaces
  `sim-band-gain`.
- **Resolving at load into a scenario of concrete IDs:** the default run's IDs are not another run's.

## Consequences
- **Code:** `skein-sim-model`'s `scenario::targets` (references, the draw, the roster) and `scenario::script` (the
  tables as written, a run's tables); the raw tables are generic over how they name a node; `SizeError::Table`;
  `random`'s purpose `draw` and `Stream::score`; `check`'s `targets:`.
- **Files:** `sim/scenarios/chain-k.toml`, `chain-k-mesh24.toml`; `sim/comparisons/chain-k.toml`;
  `nix/tests/vm/sim-chain-k.{nix,py}` (`experiments.sim-chain-k`); `sim-band-gain` removed.
- **Plan text:** 08 §2.2 (the purpose), §2.4 (targets), §2.5 (`chain-k`), the experiments; 12 §5 (S2.14b, S2.14d,
  S2.14e).
- **Risks:** a file that scales can be valid at its default size and fail at another; `checks.sim-scenarios` builds
  each library file at its sizes, and the error names the table. A draw's members change with the size, by design.
