# ADR-225 An unread link holds back only the interface's actions; a lower TX power stops a running band **[Amended by ADR-226: item 3, an adopted band's level in force is the higher of radiod's own level and its shell's bound, or unknown, which stops the band; ADR-227: item 3, a set that does not report done counts at its level]**

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-217 items 1 and 2 (what waits on an unread link, and when a band shows
  `link-unread`), ADR-196 item 5 (a stopped unit's restart) and ADR-191 item 1 (an adoption of radiod's own
  interface keeps the level radiod set on it) (risk:high: TX power)
- **Issue / PR:** #855, #925

## Decision
Owner decisions of 2027-01-01 on #925 (item 3 is risk:high).
1. **`link-unread` only with nothing else planned:** a band that should run whose link is unread shows the reason
   `link-unread` (ADR-217 item 2) when no action is planned for it, a running band included: with the link unread,
   the readings cannot show that it runs as desired, so it shows `link-unread`, not `runs`. Where a stop or a card
   setting is planned, the band shows those actions.
2. **Stops and the card's settings still plan:** while the link is unread, only `create-interface` and the actions on
   the interface after it (`ipv6-off`, the TX power, the start, `set-mesh-nolearn`) wait (ADR-217 item 1). A stop that
   is due needs no reading of the link and comes: ADR-196 item 4's stop of a unit that may run on a band radiod has no
   record of, and the stop of a band that runs with another plan. The card's regdomain and coverage class are the
   wiphy's, set from their own readings (ADR-210), and come too.
3. **A lower TX power stops a running band:** a running band whose TX power must go below the level radiod knows to be
   in force is stopped (owner decision of 2027-01-01). That is a band with an interface, radiod's own or one that runs
   with the desired plan, whose unit may run (read running, or unread), whose link is unread and whose formula level
   (05 §2.3) is below the level in force; the reason is `tx-power-lowered`. The level in force is the one radiod knows:
   the level it set last on the band's interface, before a start that did not report done too (a start that timed
   out may have come up all the same, ADR-192), which an adoption of that interface keeps (ADR-191 item 1); or, on a
   band the shell adopted on an interface radiod did not set a level on, which records none, or one started at the
   driver's default (L5, which no shipped profile reaches), the formula's level of its plan, at the card's maximum
   read now. A level kept this way never lets a start skip its set: every start sets it again (ADR-193 item 2). That
   covers an `/apply` that raises the antenna gain or lowers the power request (05 §5.3), on a band radiod started,
   adopted or tried to start. A card's maximum read below the level radiod set stops the band too, though mac80211
   may already cap it there: the safe direction. An equal or higher level stops nothing for this reason, and nor does
   a lower one where the unit is read `inactive` or `failed`: nothing transmits (*Why*). Once the link is read again,
   the band gets its interface and starts at the formula's level, set before the join (ADR-193).
4. **ADR-196 item 5's restart waits for the link:** a band that should run, recorded started, whose unit reads
   inactive or failed, is started again once its link is read; a start is one of the actions after a creation
   (item 2, ADR-217 item 1).

## Why
- **A stop is the fail-safe action:** it goes through systemd, not netlink, so it works while the netlink reads fail,
  and it needs no reading of the link. ADR-217's *Why* keeps ADR-196 item 4: an unread unit is treated as one that may
  run.
- **A unit read `inactive` or `failed` transmits nothing:** wpa_supplicant 2.12.2 (ADR-084) joins the mesh as the
  socket's owner (`NL80211_ATTR_SOCKET_OWNER`, `src/drivers/driver_nl80211.c:13184`, `nl80211_join_mesh`), the
  kernel records that socket as the mesh's owner (Linux 7.3.9 `net/wireless/nl80211.c:15407-15408`) and leaves the
  mesh when it closes (`net/wireless/sme.c:1596-1597`, `cfg80211_autodisconnect_wk` → `cfg80211_leave_mesh`), and
  systemd reports `inactive` or `failed` only once the unit's processes are gone (ADR-196 item 4). So such a band's
  interface is no longer joined and sends no mesh frames. This holds while the supplicant is the one joiner and joins
  as the socket's owner; a change of joiner revisits it.
- **An EIRP above the profile's limit** (05 §2.3): a lower level cannot be set on an interface the core has not read,
  and holding the old one would transmit above the new limit for as long as the link reads fail. The stop ends the
  transmission, and the restart sets the new level before the join.
- **The level in force of an adopted band:** after every radiod restart the shell adopts the bands that run
  (ADR-191), which records no level on an interface radiod did not set one on, so the rule takes the adopted plan's
  formula level, the level radiod sets for that plan. On radiod's own interface the adoption keeps the level it set:
  the core knows it, and a set of the new level may have failed with the same netlink that leaves the link unread.
  An antenna change written while radiod was down is not seen this way; the read-back after the join (A12) shows it
  once the link is read. #969 keeps the level radiod set across its restarts in `/run/skein/radiod` (ADR-209) to
  make this level exact.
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
- #969 (before #45): the level radiod set, kept across its restarts, for an adopted band's level in force.
