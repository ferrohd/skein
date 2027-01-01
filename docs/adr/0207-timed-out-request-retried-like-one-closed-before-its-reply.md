# ADR-207 A timed-out request is retried like one closed before its reply **[Amended by ADR-222: a POST with `If-None-Match: *` is a conditional POST too]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-184 item 4 (which failures are retried); 07 §7
- **Issue / PR:** #658 (S3.01l)

## Decision
Owner decision of 2026-12-31. A request whose 10 s timeout expired, or whose connect met `EAGAIN` (the server's
listen backlog full), is retried as one whose connection closed before the reply: for GET, PUT and radiod's
conditional POST (`/apply` with `If-Match`, ADR-182 item 4), with ADR-184's backoff, and never for a plain POST.
ADR-184 item 4's other rules stay: a connection that fails to open with `ENOENT` or `ECONNREFUSED` is retried for any
method, a 503 for GET, PUT and the conditional POST, and a 4xx or any other 5xx never.

## Why
- **A timeout means a restart:** the timeout is the peer's `WatchdogSec` (ADR-184 *Why*), so a peer silent for that
  long is being restarted, and the retry reaches it once it is back. Not retrying would hand the caller an error
  during exactly the outage ADR-184's retries are for.
- **A full backlog is a server that runs but does not accept:** a non-blocking connect to a Unix socket whose
  listener's queue is full fails with `EAGAIN` (Linux 7.4 `net/unix/af_unix.c:1735-1738`; connect(2)), and tokio's
  connect is non-blocking. That is the state a timeout shows, not a missing socket.
- **The methods:** GET and PUT can be repeated; a repeated conditional POST after a lost reply gets 412 and sends the
  client to `/state` (ADR-182 item 4). A plain POST may have run already, so it keeps ADR-184's rule: retried only
  when its socket is missing or refuses.

## Rejected alternatives
- **Never retried:** a caller sees a timeout while its peer restarts.
- **Retried for every method:** against ADR-184's POST rule, a plain POST could run twice.

## Consequences
- S3.01l (#658): the retry table's cases for a timeout and for `EAGAIN`, per method, in its paused-clock tests.
- 07 §7: the retry sentence. ADR-184 marked.
