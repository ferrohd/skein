# ADR-196 skein-radio-core plans a band's interface creation as an action of its own, before its TX power

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-193's Consequences (the order of `plan::in_order`)
- **Issue / PR:** #701 (S3.02m), found in its PR #754

## Decision
Owner decision of 2026-12-31.
1. **An action of its own:** when a band's interface does not exist, skein-radio-core plans `create-interface` for it,
   for every card. The start then starts the band's wpa_supplicant unit and joins; it no longer creates the interface.
2. **The order:** stop, regdomain, create interface, TX power, start. The TX power is set on an interface that exists,
   whichever path the card's quirk module takes (ADR-193 item 3).
3. **The shell runs it** through the nl80211 layer, which creates the mesh points (S3.02).

## Why
- **Per-interface TX power needs the interface:** on mt7996e, one wiphy carries both bands, so its quirk module sets the
  TX power per interface (ADR-193 item 3), which mac80211 accepts only on an interface that exists.
- **One action, one effect:** a TX power action that also creates an interface on some cards would hide a
  card-dependent side effect from the plan, its reasons and `/state`.
- **The core already observes interfaces:** it plans `interface-gone` from the readings, so the action follows from
  state it holds.
- **`/state` mirrors the action set** (S3.01q): deciding it now keeps that wire enum from changing after it is fixed.

## Rejected alternatives
- **The shell's TX power action creates the interface on per-interface cards:** a hidden, card-dependent side effect.
- **Deciding in S3.02:** `/state`'s action enum (S3.01q) would change after it is fixed.

## Consequences
- skein-radio-core: the action, its reasons and its place in `plan::in_order` (PR #754); the snapshots follow.
- S3.01q: `/state`'s actions include `create-interface`. S3.02: the shell's interface creation runs as this action.
