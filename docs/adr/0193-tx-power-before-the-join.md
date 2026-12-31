# ADR-193 radiod sets a band's TX power before the band joins its mesh **[Amended by ADR-196: the interface is created by an action of its own, before the TX power]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends 05 §5.2 steps 5–6 (risk:high: TX power)
- **Issue / PR:** #701 (S3.02m)

## Decision
Owner decision of 2026-12-31 (risk:high).
1. **The order:** compute `tx_total` (05 §2.3; `card_max` is read from the wiphy without an interface), set the TX
   power on the band, then start wpa_supplicant and join (`mesh5` after its CAC), then read back channel, width and TX
   power after the join (A12).
2. **Reapplied before every start:** after every interface creation and every driver reload, before the band's unit
   starts.
3. **The setting path is the card's quirk module's** (07 §7.6): per wiphy where a wiphy carries one band (hwsim; mt7915e
   if V-REG-19 confirms one wiphy per band), per interface where one wiphy carries both bands (mt7996e).
4. **Verified:** S3.02's VM test on hwsim (the level acknowledged before the join, read back after it, seen on the first
   beacon); V-REG-19 on the reference cards at WPR.2 (09: the bench platform with the card's quirk module), that the
   chosen path reaches the firmware before the first beacon. The order holds meanwhile; a card whose path fails V-REG-19
   gets its own decision.

## Why
- **The window today is at the regulatory maximum:** with no setting, cfg80211 gives a channel the regdb's EIRP limit
  as its maximum power, with no antenna gain taken off (Linux 7.4 `reg.c`), and a joined interface runs at it. With
  the default 5 dBi antenna that is up to 5 dB above `mesh24`'s EIRP limit and 4 dB above `mesh5`'s, beyond even the
  30 dBm TPC limit (EN 301 893 Table 2).
- **mac80211 accepts it before the join:** a per-interface level is stored and applied when the channel context is
  assigned at the join, before beaconing starts; a per-wiphy level is inherited by every new interface (Linux 7.4
  `cfg.c`, `chan.c`, `link.c`). wpa_supplicant 2.12.2 sets no TX power, so it survives a unit restart.
- **The driver catch:** mt7915e applies only the per-wiphy level at once; a per-interface one waits for the next
  channel-context recompute (Linux 7.4 `mt7915/main.c`, `mac80211/cfg.c`). mt7996e carries both bands on one wiphy and
  applies the per-interface level (`mt7996/main.c`). Hence the path per driver.
- **Today's code already sets it before the join** in practice (the start job ends at the fork; `mesh5` waits for its
  CAC), while 05's text says after: the text follows what must hold.

## Rejected alternatives
- **After the join, waiting for it:** a window at the driver's default power on every start, unmeasured, and unbounded
  on mt7915e's per-interface path.
- **Join at a low power, then raise it:** no value in docs/plan but A16's 0 dBm, weaker peering during the join, and the
  same path problem when raising.
- **A device-tree power cap:** the antenna gain is a node setting, so a cap cannot follow it.

## Consequences
- 05 §5.2's steps reordered. skein-radio-core's `plan::in_order`: stop, regdomain, TX power, start.
- S3.02: the order and its hwsim checks. S3.03: the setting path per quirk module. 10: V-REG-19 (WPR.2).
