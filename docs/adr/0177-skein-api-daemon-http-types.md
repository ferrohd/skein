# ADR-177 `skein-api`: the daemons' HTTP and SSE types **[Amended by ADR-190: items 2–3, no conversion in skein-api, skein-common its only Skein dependency; ADR-198: items 2–3, the domain's types as the source of truth, skein-api depends on the domain crates; ADR-214: item 3, `headers` for the entity tags]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** — (adds a crate to 07 §6.3; AGENTS.md's parse-at-the-boundary list)
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01d (decision), S3.01h (crate)

## Decision
Owner decision of 2026-12-30.
1. **A new pure crate, `skein-api`** (layer 1, ADR-176), holds the bodies of each daemon's Unix-socket HTTP API
   (ADR-014, 07 §7): requests, responses and the payloads of the SSE events, one module per daemon, starting with
   radiod's `/status`, `/state` and `/apply` (S3.01h; what `/apply` carries is decided by S3.01g, ADR-182, reserved).
2. **Wire types, not domain types:** serde derives; servers and clients parse them into domain types where they enter
   (AGENTS.md gains "daemon API bodies" in its list). Cores do not depend on it (ADR-175 item 7).
3. **Its dependency list:** `skein-common`, `serde`, `thiserror`, `strum`; `serde_json` for its tests.
4. **One format per image:** every daemon and client on a node, and the simulator that reads them, is built from one
   revision (07 §5), so there is no compatibility layer between versions; golden JSON files pin the format, shared
   by the server's and the clients' tests.

## Why
- gossipd's `/nodes` alone has six clients (radiod S4.06, dashboard S7.03/S7.06, cotd A1.05, pttd A2.06, videod A3.02,
  skeinctl); a binary crate's types cannot be imported, so without a crate each client copies them.
- skein-common is the crate whose edit rebuilds everything, and it holds the risk:high code; the API bodies change
  with every daemon task from S3 to S7.
- In skein-runtime, every client of a type would link tokio and axum.

## Rejected alternatives
- **In skein-common:** a wire format in the pure, risk:high crate, and API churn rebuilding every crate.
- **In skein-runtime:** tokio and axum for every user of a type.
- **Library targets of the daemons:** clients would depend on executables and link their dependencies.
- **Protobuf or OpenAPI with generated code:** ADR-014 chose JSON; one language on both ends.

## Consequences
- 07 §6.3 row; 07 §7 references it; AGENTS.md list; its dependency list in `nix/rust.nix`.
- S3.01g (ADR-182, reserved) decides `/apply`; S4.01b (ADR-187, reserved) the types by which local state and events
  reach gossipd.
