# ADR-091 Scenario format: node.toml settings, groups that scale, fields added by the tasks that use them **[Amended by ADR-092: items 4 and 7; ADR-103: routes, `geo_origin`; ADR-104: random waypoint, random placement; ADR-105: t = 0; ADR-110: flow names and windows, `probe`; ADR-114: the scenario code in `skein-sim-model`; ADR-195: a group's `name`]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends 08 §2.2/§2.4 (the format), 07 §6.2 (`skein-sim` is a library and a binary), 12 §5
  (S2.05 split into S2.05a/S2.05b; S2.02, S2.06, S2.07, S2.09, S2.10, S2.13)
- **Issue / PR:** #31 (S2.05a)

## Decision
Owner decisions while planning S2.05.
1. **One scenario, several sizes.** The same scenario runs at 5, 20 and 50 nodes (12 §4, S2.14, S3.14).
   - **Nodes:** `[[nodes]]` are nodes with a role and a fixed ID. `[[groups]]` fill a run up to N nodes and take the
     lowest free IDs, group after group.
   - **Group counts:** a group has a fixed `count`, or `count = "rest"`. The groups that take the rest share what
     the fixed nodes leave, evenly; earlier groups take one more where it does not divide.
   - **Size:** `node_count` is the size by default, and `--nodes N` overrides it. Both need groups: without them a
     run has exactly its `[[nodes]]`.
   - **Placements:** chain (eastwards) and grid (rows eastwards, stacked northwards; ⌈√members⌉ columns unless
     `columns` is given). Random placement arrives with S2.06, together with the seeded random generator whose
     output must not change between releases (ADR-081).
2. **Node settings in `node.toml`'s layout** (07 §9, one name per setting as ADR-085 item 1).
   - **Levels:** scenario-wide `[settings]`, then a node's or group's `settings`, merged key by key: nested tables
     merge, other values and arrays are replaced.
   - **The node ID** comes from the scenario (`id` or the group); `node.id` in settings is refused.
   - **What moves:** the profile and the mesh name become settings (`node.profile`, `mesh.name`), as do the mounting,
     antenna gains, gateway and EUD default route.
   - **Simulator-only keys stay outside:** `trajectory`, and the EUD namespace (`eud = { attached, igmp }`).
3. **Settings are checked by the node's parser** (`skein_common::config::NodeToml`): a key a node could not read
   fails the scenario. `skein-sim check --node-config <image's /etc/skein>` also runs the node's own checks (05 §4)
   and reports what each band would do:
   - an unreadable `node.toml` is an error;
   - a band the node would take down is reported but allowed, since a scenario may test it.
4. **Kinds and fields come with the tasks that use them.** A kind or key the scenario format does not define yet is
   refused as unknown. Each task adds its own:
   - `[[events]]`, `[[traffic]]` and `[[assert]]` with the kinds 08 §2.4 lists: S2.05b, with the fields 08 defines;
   - the parameters of `link_degrade` and `jam_band`: S2.09;
   - the fields of the other traffic kinds: S2.10;
   - assert metrics: S2.13;
   - `model` trajectories and random placement: S2.06;
   - further propagation models and parameters: S2.07;
   - obstacles: the task of the first scenario that needs them.
5. **Propagation placeholders in code.** `[bands.<band>]` is optional. Named constants hold 08 §2.2's placeholders
   (exponent 3.0 / 3.3, shadowing 6 / 8 dB), so a calibration (HW-M2) changes every scenario at once.
6. **Conventions:**
   - **Frame and time:** positions are metres in a local frame (x east, y north), with the antenna height above
     ground; t = 0 is the start of the run.
   - **Name:** the scenario name is lowercase words joined by hyphens, and names the report directory (08 §2.6).
   - **Defaults:** a route's `offset_s` defaults to 0. An EUD sends IGMP unless `igmp = false` (08 §2.1's optional
     mode).
   - **Passphrase:** the mesh passphrase is never in a scenario; the testbed makes one per run (S2.02).
7. **S2.05 is split.** S2.05a covers the crate, `skein-sim check`, the header, bands, nodes, settings, trajectories
   and sizes; S2.05b covers events, traffic and asserts. S2.02, S2.06 and S2.07 need only S2.05a.

## Why
- **Sizes:** 12 runs one scenario at several sizes (`nix run .#sim -- --nodes 50 <scenario>`), and `chain-k` has
  k = 2–8. A fixed node list cannot, and one file per size multiplies and drifts. A single size parameter keeps the
  format declarative: no expression language to define and test (OMNeT++'s parameter studies are the full form of
  the idea).
- **`node.toml`'s layout:** 08's example named settings differently from `node.toml` (`gateway.uplink` vs
  `gateway.uplink_enabled`), the drift ADR-085 item 1 removed from Nix. With one layout, a scenario sets a node the
  way an operator does, and the node's own parser checks every key: the runtime configuration path the hardware uses
  is the one the simulator exercises (ADR-090).
- **Fields with their tasks:** the plan defines neither the parameters of most event and traffic kinds nor the
  assert metrics (AGENTS.md: never guess). A field designed with the code that uses it can be tested at once;
  refusing unknown keys keeps scenarios from naming fields that do nothing.
- **Placeholders in code:** they are placeholders until WPR calibrates them; one change should reach every scenario.

## Rejected alternatives
- **Named parameters** (`[params]`, `--set k=6`): more flexible, but an expression language to define and test.
- **One file per size**, by hand or generated: files multiply and drift.
- **08's example keys** with a mapping to `node.toml`: two names per setting.
- **The full schema now:** fields designed before their code, in an ADR the implementing tasks would then amend.
- **Random placement now:** the generator choice belongs with S2.06's mobility models, which need it too.

## Consequences
- **Code:** a new crate, `crates/skein-sim` (library and binary); `skein_common::config::NodeToml` (S2.05a, first
  PR).
- **Tests:** example scenarios in `crates/skein-sim/tests/scenarios/` load, run at 5, 20 and 50 nodes where they
  scale, and pass the node checks on the Nix-generated fixtures.
- **Docs:** 08 §2.2/§2.4, 07 §6.2, 12 (S2.05a/S2.05b; 148 issues); a new issue for S2.05b.
