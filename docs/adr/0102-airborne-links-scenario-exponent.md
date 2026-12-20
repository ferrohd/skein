# ADR-102 Airborne links keep the band's model; a relay scenario lowers the band's exponent

- **Status:** Accepted
- **Date:** 2026-12-21
- **Amends / supersedes:** ADR-101 item 6 (settles its open air-to-ground model); 08 §2.2
- **Issue / PR:** #236

## Decision
Owner decision on #236 (option 1).
1. **No air-to-ground model.** A link with a `uas` end uses its band's log-distance model, as every other link
   (ADR-101 item 1).
2. **A scenario with an airborne relay sets the band's exponent** in `[bands.<band>]` (`pathloss_exponent`, 08 §2.4)
   for all of its links, with the value's source in a comment.
3. **`mixed` sets `mesh24`'s exponent to 2.0, free space,** as its relay (node 200, 120 m up) is in line of sight of
   the tripod 717 m away. That link then receives −68.5 dBm (−97.0 dBm at the placeholder 3.0), above `mesh24`'s
   `mesh_rssi_threshold` (−80 dBm, 04 §4.1). `mesh5` keeps its placeholder: the relay runs `mesh24` only (05).

## Why
- **Simple:** no new model, parameters or data before calibration (HW-M2); the scenario format already carries the
  exponent (ADR-091).
- **Free space is the physics of line of sight,** not a calibrated value: 2 is the exponent of the free-space loss
  that ADR-101's model starts from. Above about 2.4, the relay link of `mixed` falls under the threshold.

## Rejected alternatives
- **Free space for links with a `uas` end only (#236 option 2):** a second rule in the link budget, optimistic at
  low altitude.
- **3GPP TR 36.777's air-to-ground model (option 3):** several parameters to take over and test, ahead of data.
- **Measure first (option 4):** `mixed`'s relay events would exercise no link until HW-M2.

## Consequences
- **Scenarios:** every `mesh24` link of `mixed` is free space; its ground nodes hear each other up to about 1.8 km at
  −80 dBm, so its `mesh24` is one hop. Scenarios without relays keep the placeholders.
- **Tests:** the `mixed` relay reaches its tripod over `mesh_rssi_threshold` (`skein-sim`'s scenario tests).
- **Later:** a calibrated air-to-ground model, if HW-M2's data asks for one, is a new ADR.
- **Docs:** 08 §2.2.
