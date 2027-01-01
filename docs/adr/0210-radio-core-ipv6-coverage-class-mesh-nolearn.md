# ADR-210 skein-radio-core plans IPv6 off, the coverage class and `mesh_nolearn` as actions of their own

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-196 item 2 (the order) and ADR-063 (`mesh_nolearn` through `iw`); 04 §4.1–§4.2,
  07 §5.2, §6.3, §7.6, 03 §5 and 11 (`mesh_nolearn` over nl80211, the coverage class from the distance); 05 §2.1 and
  §4 (a check of the profile's distances, A18; risk:high)
- **Issue / PR:** #45 (S3.02)

## Decision
Owner decision of 2026-12-31; the start a trigger after `ipv6-off` with the TX power in its plan, mt7996e's coverage
class and the distance check (items 4 and 6) from the owner's follow-up answers (2026-12-31/2027-01-01). Each of items
1–3 is an action skein-radio-core plans from its readings, with its reasons, shown in `/state`:
1. **`ipv6-off`:** `disable_ipv6` = 1 on a band's interface before the interface comes up (ADR-180 items 3 and 9),
   planned after the interface is created and for an interface the shell reads with IPv6 on.
2. **`set-coverage-class`:** one value per node (04 §4.2), set when the value read from the wiphy differs.
   - The value is the coverage class of the largest of the bands' distances, as `iw phy <phy> set distance` computes
     it: `(d + 449) / 450` in integer arithmetic, `d` in metres, refused above 255 (iw 6.17 `phy.c:678-687`: the
     round trip at 300 m/µs, in classes of 3 µs, IEEE 802.11-2007 table 7-27, rounded up). 04 §4.1's 5000 m gives 12.
   - Where the card's quirk module says the card has no coverage class, or reads it `Unverified` (ADR-211), the core
     plans none and says why; the shell hands it that answer as observed hardware (ADR-185 item 3). hwsim has none:
     mac80211 answers `EOPNOTSUPP` for a driver without `set_coverage_class` (Linux 7.4
     `net/mac80211/driver-ops.h:423-438`, `cfg.c:3989-4000`), and hwsim has no such operation.
3. **`set-mesh-nolearn`:** `mesh_nolearn` = 1 on a band's mesh point, planned after the join from a read-back of it.
   Before the join the kernel refuses it with `ENOLINK` (Linux 7.4 `net/wireless/nl80211.c:11116-11117`).
4. **The order** becomes: stop, regdomain, create interface, ipv6-off, TX power, start.
   - **The start comes a trigger after `ipv6-off`** (ADR-180 item 9, kept): `start` takes the `Ipv6Off` proof, which
     only the observation mints, so the plan that writes `ipv6-off` does not start the band. The next observation
     reads IPv6 off and mints the proof, and the plan after it starts the band; ADR-183's observation after radiod's
     own actions makes that one cycle.
   - **The TX power goes in the start's plan,** set right before the start (ADR-193 items 1 and 2). A new interface
     therefore takes two plans: plan N creates the interface and writes `ipv6-off`; plan N+1, after the observation
     that reads IPv6 off, sets the TX power and starts the band.
   - **`set-coverage-class` stays before the first start,** per node: a wiphy setting, it needs no interface. mt7996e
     drops a class set while its phy is not running (Linux 7.4 `mt7996/mac.c:2139-2140`), so its coverage-class field
     reads `Unverified` (ADR-211): an `Unverified` class is not planned, with its reason, and mt7996e's place, after
     the join, is decided at WPR.
   - `set-mesh-nolearn` follows each band's join.
5. **S3.02 adds them,** with their nl80211 requests in skein-netlink and the sysctl write behind a port of radiod's
   shell (ADR-180 item 9).
6. **A profile distance above 114 750 m fails the build:** a Nix assertion on the profile data (A18, 05 §4) refuses a
   band's `distanceM` whose coverage class would exceed 255, the largest (iw's formula gives 255 for 114 750 m and 256
   for 114 751 m). risk:high, covered by this owner decision; it lands with S3.02's core PR (#826).

## Why
- **One action, one effect** (ADR-196 *Why*): a coverage class or a `mesh_nolearn` set as a side effect of `start`
  would be hidden from the plan, its reasons and `/state`; one set on a wpa_supplicant event would be lost if radiod
  restarted before the join.
- **Level-triggered:** a read-back makes the core plan `mesh_nolearn` again for an interface a driver reload recreated
  or that a restarted radiod adopted, and the coverage class only when it differs. The wiphy dump carries the class
  (Linux 7.4 `nl80211.c:3213`).
- **The conversion:** 04 §4.2 and 07 §7.6 say `iw phy set distance` but give no formula; iw's rounds up, so the ACK
  timeout covers the whole distance.
- **hwsim:** the module already knows, so radiod plans nothing there instead of failing at every trigger (stock Linux
  7.4 `drivers/net/wireless/virtual/mac80211_hwsim_main.c` has no `set_coverage_class`).
- **Before the start, by driver:** mt7915e stores the class (Linux 7.4 `mt7915/main.c:1132`) and writes the stored class
  again at every channel set (`:349`); mt7996e writes it only in the request itself (`mt7996/main.c:2326-2327`), where
  a phy that is not running returns first.
- **The distance check:** profile data is checked only by Nix, and the node trusts it (ADR-076), so a distance no class
  can express is refused where the profile is built, not met by radiod at run time.
- **`/state`'s action set grows once,** in S3.02, before its first client (the dashboard and skeinctl, S7).

## Rejected alternatives
- **IPv6 as an action, the coverage class and `mesh_nolearn` as effects of `start`:** the hidden effects ADR-196
  rejected.
- **`mesh_nolearn` from the shell on `MESH-GROUP-STARTED`:** outside the plan, and lost across a radiod restart before
  the join.
- **The coverage class as a node section beside the band plans:** a new `/state` shape.
- **Trying the coverage class on hwsim and reading `EOPNOTSUPP` as "unsupported":** a failed action until the reading
  lands, for what the quirk module already says.
- **Starting the band in the plan that writes `ipv6-off`,** on the write's success: the proof would come from a write,
  not from an observation, against ADR-180 item 9.
- **radiod refusing a distance beyond class 255 at run time:** profile data is not checked again on the node
  (ADR-076).

## Consequences
- skein-radio-core (S3.02): the readings (IPv6 per interface, the coverage class per node, `mesh_nolearn` per band),
  the three actions with their reasons and places in `plan::in_order`; skein-api's `/state` and its golden files
  follow (ADR-198).
- skein-netlink (S3.02): the coverage class through `NL80211_CMD_SET_WIPHY`, `mesh_nolearn` through
  `NL80211_CMD_GET_MESH_CONFIG` and `NL80211_CMD_SET_MESH_CONFIG`, with recorded replies of the `EOPNOTSUPP` and
  `ENOLINK` refusals and their header-numbers constants.
- S3.02's core PR (#826): A18 in `nix/lib/regulatory.nix`, with its eval cases.
- S3.03: the quirk module's coverage-class field (ADR-211). S3.04: `mesh-3` checks `mesh_nolearn` set by radiod.
- 04 §4.1–§4.2, 05 §2.1 and §4 (A18), 07 §5.2, §6.3, §7.6, 03 §5 and 11's `mesh_nolearn`. ADR-196 and ADR-063 marked.
