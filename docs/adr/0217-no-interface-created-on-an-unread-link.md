# ADR-217 skein-radio-core creates no interface while the band's link is unread **[Amended by ADR-225: items 1 and 2, stops and the card's settings still plan, `link-unread` only with nothing else planned, a lower TX power stops a running band]**

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-196 item 1 (when `create-interface` is planned)
- **Issue / PR:** #45 (S3.02)

## Decision
Owner decision of 2027-01-01.
1. **No `create-interface` on an unread link:** while a band's link reading is unknown, skein-radio-core plans no
   `create-interface` for it, nor the actions that act on the interface after it (`ipv6-off`, the TX power, the start,
   `set-mesh-nolearn`; ADR-210's order).
2. **The band waits with its reason,** `link-unread`, shown in `/state`; the next observation that reads the link plans
   it again (level-triggered, ADR-183).

## Why
- **Unread is unknown, not absent:** the core cannot tell whether the interface exists. It already acts on nothing it
  has not read: an unread regdomain or coverage class is not set (ADR-210), and an unread unit is treated as one that
  may run (ADR-196 item 4).
- **A creation over an interface that exists** fails, and ADR-189 would plan it again at every trigger.

## Rejected alternatives
- **Create the interface anyway:** a failing action at every trigger while the link stays unread.
- **Treat an unread link as absent:** the same, and a wrong reading shown in `/state`.

## Consequences
- skein-radio-core (S3.02): the wait and its reason `link-unread`; skein-api's `/state` carries it (ADR-198), its golden
  files follow.
- ADR-196 marked.
