# ADR-184 The daemons' Unix-socket HTTP: axum servers, hyper clients, prometheus-client; backoff from 1 s by 1.6 to 15 s **[Amended by ADR-207: item 4, a timed-out request is retried like one closed before its reply; ADR-215: items 1 and 2, bodies capped at 2 MiB by one `BODY_LIMIT`]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends 07 §6.2 (the stack) and §7 ("retry with backoff": the values)
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01k

## Decision
Owner decisions of 2026-12-30.
1. **Servers: axum on hyper,** HTTP/1.1 on each daemon's Unix socket: `axum::serve` on a `tokio::net::UnixListener`,
   with SSE and graceful shutdown from axum's `tokio` feature, and no default features beyond `http1`, `tokio` and
   `json`. axum's types (`Router`, extractors) stay inside skein-runtime and the shells.
2. **Clients: hyper's connection API:** a `UnixStream` and `hyper::client::conn::http1::handshake` through
   hyper-util's `TokioIo`, with no pool: a connection per request, one held per SSE stream. A client-only binary
   (skeinctl, skein-sim's sampler of #283) links hyper's client side alone.
3. **Metrics: prometheus-client,** its OpenMetrics text exposition at `/metrics`. #283's sampler, the dashboard's
   aggregate (03 §6.7) and a laptop's Prometheus read this format.
4. **Retry and backoff:**
   - **Exponential, without jitter:** the first retry after 1 s, each delay 1.6 times the one before, capped at 15 s.
     A request times out after 10 s.
   - **Retried:** a connection that fails to open (`ENOENT`, `ECONNREFUSED`), for any method; a 503 or a connection
     closed before the reply, for GET and PUT only. POST only for radiod's `/apply`: with its `If-Match` (ADR-182), a
     repeat after a lost reply gets 412 and sends the client to `/state`. A 4xx is never retried.
   - **SSE:** the same backoff; after a reconnect the client reads the snapshot (`/status`, gossipd's `/nodes`)
     before the stream, as radiod observes again after a lost event (ADR-183); the backoff resets when the stream's
     headers arrive.
   - **Who retries:** a daemon retries in a task, never in the loop that pings the watchdog (ADR-175 item 5), until
     its peer is back or the node reboots. #283's sampler skips a service that is down. skeinctl's behaviour is
     S7.09's.

## Why
- **The values:**
  - 1 s and 1.6 are gRPC's connection backoff
    (https://github.com/grpc/grpc/blob/master/doc/connection-backoff.md).
  - The cap is T27's service recovery limit (≤ 15 s; 07 §8.1, 08 §4 T27), so a client reconnects within one cap of a
    restarted peer's return; gRPC's 120 s cap is for remote backends.
  - The timeout is `WatchdogSec=10s` (07 §8.1): a peer that does not answer within its own watchdog period is being
    restarted.
  - No jitter: a node has few clients per server, and fixed delays keep paused-clock tests exact.
- **The stack is already the plan's:** ADR-012, ADR-013, AGENTS.md and 07 §6.1 name axum, and the dashboard (S7.01)
  brings it in anyway, so one server stack serves the daemons and the dashboard.
- **ADR-081's vetting** (item 4: a framework needs an ADR). The cost is from a scratch workspace resolved on
  2026-12-30; S3.01l repeats it with the workspace's features.
  - **Fit:** axum serves a Unix listener (axum 0.8.9); hyper's client handshake runs on any I/O stream (hyper 1.13.1,
    hyper-util 0.1.23); prometheus-client 0.26.0 writes the complete OpenMetrics exposition.
  - **Guarantees:** hyper is 1.x; axum is 0.x, so a minor release may break, and its types stay behind skein-runtime
    and the shells; prometheus-client is the Prometheus project's client, with `#![forbid(unsafe_code)]`.
  - **Our rules:** all three are tokio-native, and their types stay at the boundary.
  - **Health:** axum and hyper are tokio-rs projects; prometheus-client is the Prometheus project's (cargo-deny runs in
    S3.01l).
  - **Cost:** axum without defaults with hyper's client is 41 packages, 21 new to `Cargo.lock`; prometheus-client is
    15, 8 new.

## Rejected alternatives
- **hyper alone, on both ends:** own routing and SSE framing where a vetted crate fits (ADR-081 item 1), and two
  server stacks once the dashboard runs axum.
- **reqwest as the client:** a connection pool and a URL and IDNA stack the sockets don't need (66 packages, 47 new).
- **hyperlocal, warp, actix-web:** respectively unmaintained since 2024, or a second framework beside the dashboard's
  axum.
- **prometheus (tikv), or metrics with metrics-exporter-prometheus:** not the crate 07 §6.1 names; a process-wide
  recorder behind macros.
- **A fixed interval:** more attempts in a long outage. **Jitter:** few clients per node, and seeded randomness in
  tests for no gain. **gRPC's 120 s cap:** a client could wait up to two minutes after its peer returned.
- **Socket activation** (connections wait in the backlog during a restart): not in the plan and a decision of its
  own; timeouts and 503 would still need the retry.

## Consequences
- 07 §6.2 (hyper for the clients) and §7 (the values).
- S3.01l adds axum, hyper, hyper-util, http-body-util and prometheus-client to `[workspace.dependencies]` and
  skein-runtime's dependency list, with only these features; S4.06, #283 and S7 use the client.
