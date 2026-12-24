# ADR-119 A node's checks can be previewed without its passphrase

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-098 item 7 (the stand-in passphrase of the simulator's node checks)
- **Issue / PR:** #312 (item 19), #338

## Decision
Owner decision after the Rust review of 2026-12-24.
1. **`skein_common::config::preview`** runs every check `assess` runs, in the same order, with the passphrase (and
   only it) assumed provisioned. The node ID and the mesh name still come from the node's configuration and are checked
   as `assess` checks them.
2. **A preview cannot hold or pass on a secret:** its plans name the mesh by its ID alone (`Assessment<MeshId>`), and
   are a different type from a node's plans, so nothing that configures a radio takes one.
3. **The simulator's node checks** (ADR-098 item 7) use the preview; the stand-in passphrase goes. The node containers
   still get the run's own passphrase.

## Why
- A fake secret passed to see the bands' verdicts is a value that looks like a secret and isn't; with a type of its own,
  the verdicts need none.
- The dashboard's preview of a configuration change (S7) needs the same verdicts on a node that is not provisioned yet.

## Rejected alternatives
- **`NotProvisioned` carrying the verdict the band would otherwise get:** it changes what a node reports, which ADR-079
  defines.
- **A passphrase input with an "assumed" case in `Inputs`:** one result type would not tell a preview from a node's
  configuration.

## Consequences
- `assess` and what a node does are unchanged. ADR-098 is marked.
