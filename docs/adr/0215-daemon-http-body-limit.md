# ADR-215 The daemons' HTTP bodies are capped at 2 MiB, one `BODY_LIMIT` for both ends

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-184 items 1 and 2 (the servers and the clients: a body limit); 07 §7
- **Issue / PR:** #658 (S3.01l), S3.01w (radiod `POST /apply`)

## Decision
Owner decision of 2027-01-01.
1. **One constant:** `BODY_LIMIT`, 2 MiB (2 097 152 bytes), defined once in skein-runtime, with a doc comment citing
   this ADR.
2. **The server sets it explicitly:** every daemon's router gets `DefaultBodyLimit::max(BODY_LIMIT)`, so an axum
   upgrade that changed its default would change nothing. A route whose body the plan bounds tighter keeps its own
   limit (`PUT /passphrase`: at most 63 bytes, ADR-182 item 3).
3. **The client caps replies with it:** a reply's body is read through `http_body_util::Limited` with `BODY_LIMIT`,
   and a longer one fails the request with its error kind. An SSE stream has no end and is not capped as a whole;
   whether the SSE client (S3.01v) bounds each event is left to that row.

## Why
- **axum's default, made explicit and shared:** axum 0.8.9 already caps a body at 2 097 152 bytes
  (axum-core 0.5.6 `src/ext_traits/request.rs:319-326`, through `http_body_util::Limited`), but only as a default
  of the extractors, and the client has no cap at all. One constant on both ends means a reply a server may send is a
  reply its clients accept.
- **It covers the largest planned bodies:** gossipd's `/nodes` with every node of a mesh (254, the node IDs 1–254 of
  04 §9) and a `node.toml` draft on `POST /apply` (ADR-182 item 2).

## Rejected alternatives
- **axum's default, left implicit:** an axum release could change it, and the client would stay unbounded.
- **A limit per route everywhere:** a value to choose for each route where docs/plan give one only for the
  passphrase.
- **A limit on the server only:** a client would read any length from a peer it trusts too much.

## Consequences
- S3.01l (#658): `BODY_LIMIT` in skein-runtime; `DefaultBodyLimit::max` on every router; `Limited` on the client's
  replies, with an error kind for a reply over the limit.
- S3.01w: `POST /apply`'s body limit is `BODY_LIMIT`. S3.01x: `PUT /passphrase` keeps ADR-182's 63 bytes.
- S3.01v: the SSE client's per-event bound is decided there.
- 07 §7. ADR-184 marked.
