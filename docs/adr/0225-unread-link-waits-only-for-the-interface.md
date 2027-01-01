# ADR-225 An unread link holds back only the interface's actions; a lower TX power stops a running band

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-217 items 1 and 2 (what waits on an unread link, and when a band shows
  `link-unread`) and ADR-196 item 5 (a stopped unit's restart) (risk:high: TX power)
- **Issue / PR:** #855, #925

## Decision
Owner decisions of 2027-01-01 on #925 (item 3 is risk:high).
1. **`link-unread` only with nothing else planned:** a band that should run whose link is unread shows the reason
   `link-unread` (ADR-217 item 2) when no action is planned for it, a running band included: with the link unread, the
   readings cannot show that it runs as desired, so it shows `link-unread`, not `runs`. Where a stop or a card setting is
   planned, the band shows those actions.
2. **Stops and the card's settings still plan:** while the link is unread, only `create-interface` and the actions on
   the interface after it (`ipv6-off`, the TX power, the start, `set-mesh-nolearn`) wait (ADR-217 item 1). A stop that
   is due needs no reading of the link and comes: ADR-196 item 4's stop of a unit that may run on a band radiod has no
   record of, and the stop of a band that runs with another plan. The card's regdomain and coverage class are the
   wiphy's, set from their own readings (ADR-210), and come too.
3. **A lower TX power stops a running band:** a band radiod started with the desired plan, whose unit may run (read
   running, or unread), whose link is unread and whose formula level (05 §2.3) is below the level radiod recorded
   setting, as after an `/apply` that raises the antenna gain (05 §5.3), is stopped, with the reason
   `tx-power-lowered`. An equal or higher level stops nothing for this reason, and nor does a lower one where the unit
   is read `inactive` or `failed`: nothing transmits. Once the link is read again, the band gets its interface and
   starts at the formula's level, set before the join (ADR-193).
4. **ADR-196 item 5's restart waits for the link:** a band that should run, recorded started, whose unit reads
   inactive or failed, is started again once its link is read; a start is one of the actions after a creation
   (item 2, ADR-217 item 1).

## Why
- **A stop is the fail-safe action:** it goes through systemd, not netlink, so it works while the netlink reads fail,
  and it needs no reading of the link. ADR-217's *Why* keeps ADR-196 item 4: an unread unit is treated as one that may
  run.
- **An EIRP above the profile's limit** (05 §2.3): a lower level cannot be set on an interface the core has not read,
  and holding the old one would transmit above the new limit for as long as the link reads fail. The stop ends the
  transmission, and the restart sets the new level before the join.
- **The card's settings are the wiphy's:** the regdomain and the coverage class are read and set without the
  interface.
- **`link-unread` over `runs`:** `runs` says the readings show the band as desired; with the link unread, they show
  none of the interface's state.

## Rejected alternatives
- **Hold every action while the link is unread** (#925's first form): a stop that is due would wait for a reading it
  does not need.
- **Set the lower TX power on the unread link:** the set acts on an interface the core has not read, goes through
  netlink, whose reads are failing, and fails at each trigger if the interface is gone.
- **Hold the TX power until the link is read** (ADR-217 item 1 alone): a running band keeps transmitting above its new
  limit for as long as the reads fail.

## Consequences
- skein-radio-core (#925): `Lifecycle::LinkUnread { stop }`; `StopReason::TxPowerLowered`, whose text form
  `tx-power-lowered` reaches `/state` through skein-api's `StopReasonKind` (ADR-198); `Settled::LinkUnread` only with
  nothing else planned.
- 05 §5.4 gets a row for an unread link.
- ADR-217 and ADR-196 marked.
