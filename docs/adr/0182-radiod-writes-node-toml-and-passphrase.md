# ADR-182 radiod writes `node.toml` and the passphrase file; the dashboard and skeinctl apply through its API

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-076 (who writes `node.toml` and the passphrase file); 03 §6.6
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01g

## Decision
Owner decisions of 2026-12-30.
1. **radiod is the only writer** of `/persist/skein/node.toml` and `/persist/skein/mesh-passphrase`. The dashboard
   and skeinctl send their changes to radiod's API; radiod checks them with skein-common's `config::assess` (it holds
   the passphrase and the profiles), replaces `node.toml` atomically, writes the passphrase file readable by radiod
   and gossipd only (ADR-076 item 3), and plans again after either write.
2. **`POST /apply` carries the whole draft `node.toml`:** the file radiod would write, read by `config::load`'s strict
   parser (ADR-077). One schema (07 §9) and none in skein-api; the untyped service sections pass through (ADR-076
   item 7).
3. **The passphrase has a request of its own, `PUT /passphrase`:** its body is the passphrase's bytes, read into a
   `Zeroizing` buffer sized from `Content-Length`, at most 63 bytes (ADR-076 item 3, ADR-115). No serde type holds the
   secret on either end (AGENTS.md *Secrets*).
4. **A stale draft is refused, not merged:** `GET /state` gives the file's revision as an `ETag`; `POST /apply` sends
   it in `If-Match`, and a stale revision gets 412 Precondition Failed (RFC 9110 §13.1.1, §15.5.13). A confirmation
   dialog (05 §5.3) therefore never confirms the consequences of a state another client changed.
5. **The reply is the assessment,** after the write: each band's verdict, or the error that keeps both bands down. The
   kernel's progress shows on `/state` and `/events`. A draft that does not parse is refused and not written (S7.07:
   "invalid input rejected"); one that parses but fails a band's check is written and takes that band down (05 §5.4,
   T28), as the dashboard's preview showed before sending it (ADR-119).
6. **skein-api** (ADR-177) holds `/apply`'s reply and `/state` with the revision. The draft is TOML text and the
   passphrase raw bytes, so neither has a body type.

## Why
- **One writer for two clients:** the dashboard (S7.07) and skeinctl (S7.09) apply through one service, which
  serialises their changes and keeps the atomic write in one place. The dashboard stays unprivileged, with no write
  access to `/persist`, as for the update upload, which a privileged unit installs (07 §5).
- **The secret's only writer is one of its two readers** (ADR-076 item 3). With the dashboard as the writer, the
  unprivileged service would own the passphrase file and could read it back.
- **The plan already said so in three places:** 05 §5.3 ("`skein-radiod` persists `node.toml`"), 07 §7 (radiod's
  outputs: "persisted `node.toml`"; the dashboard: "config changes via radiod") and S7.07 ("apply via radiod"). Only
  03 §6.6 and ADR-076's wording ("the dashboard only writes validated files") disagreed.
- **One schema:** the draft is the file itself, read by the parser `load` uses. Typed JSON per section would be a
  second copy of 07 §9 to keep equal.

## Rejected alternatives
- **The dashboard writes both files and radiod reloads them:** write access to `/persist` for an unprivileged
  service, which as the passphrase file's owner could read it back (against ADR-076 item 3); skeinctl would need the
  same rights.
- **The dashboard writes `node.toml`, radiod the passphrase:** two writers and two requests for one provisioning step
  (ADR-079 item 1); 05 §5.3 and 07 §7 would still disagree with 03 §6.6.
- **Typed JSON per section in skein-api:** a second copy of 07 §9.
- **The passphrase as a field of `/apply`'s JSON:** a `Serialize` secret on the client, against AGENTS.md.
- **Last write wins:** a dialog could confirm the consequences of a state another client changed.
- **202 Accepted, then poll `/state`:** the assessment is known once the write is done.

## Consequences
- 03 §6.6: the dashboard sends the draft to radiod. 07 §7: radiod's key API gains `PUT /passphrase`. 07 §9: radiod
  writes the passphrase file. ADR-076 marked **[Amended by ADR-182]**.
- skein-api (S3.01h): `/apply`'s reply and `/state` with its revision.
- S7.07 (#88) and S7.09 (#90): the dashboard and skeinctl edit through `POST /apply` with `If-Match` and
  `PUT /passphrase`.
- radiod (root) parses input from its socket, through skein-common's strict parser only; the socket's permissions
  (S3.01l) decide who may write.
