# ADR-196 skein-radio-core plans a band's interface creation as an action of its own, before its TX power **[Amended by ADR-210: item 2, IPv6 off before the TX power, the coverage class and `mesh_nolearn` as actions of their own; ADR-217: item 1, no interface created on an unread link; ADR-225: item 5, a stopped unit's restart waits for the link]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-193's Consequences (the order of `plan::in_order`)
- **Issue / PR:** #701 (S3.02m), found in its PR #754 and its review (risk:high: TX power)

## Decision
Owner decision of 2026-12-31.
1. **An action of its own:** when a band's interface does not exist, skein-radio-core plans `create-interface` for it,
   for every card. The start then starts the band's wpa_supplicant unit and joins; it no longer creates the interface.
2. **The order:** stop, regdomain, create interface, TX power, start. The TX power is set on an interface that exists,
   whichever path the card's quirk module takes (ADR-193 item 3).
3. **The shell runs it** through the nl80211 layer, which creates the mesh points (S3.02).
4. **No interface is created under a running wpa_supplicant:** the shell reads each band's unit state (its
   `ActiveState`, skein-systemd's `state`, which ADR-191's adoption reads too) into the core's readings, and the core
   plans a stop before `create-interface` whenever the unit runs or its state is unread, whatever its record says. A
   failed unit runs nothing: systemd enters `failed` only once the unit's processes are gone and no restart follows.
5. **The core acts on the unit state** (#771):
   - a band that should run, recorded started, whose unit reads inactive or failed is started again, its TX power
     first (`unit-stopped`), and retried at each trigger (ADR-189);
   - a band that should be down whose unit runs or is unread is stopped; an unread unit is stopped at every trigger
     until it is read, and the band reported unconverged meanwhile;
   - a failed unit of a band that should be down is not stopped: it runs nothing, and a stop would leave it failed, so
     the plan would never settle.

## Why
- **Per-interface TX power needs the interface:** on mt7996e, one wiphy carries both bands, so its quirk module sets the
  TX power per interface (ADR-193 item 3), which mac80211 accepts only on an interface that exists.
- **One action, one effect:** a TX power action that also creates an interface on some cards would hide a
  card-dependent side effect from the plan, its reasons and `/state`.
- **An interface that comes back under a running wpa_supplicant is joined at once:** hostap brings it up and scans
  100 ms after `EVENT_INTERFACE_ADDED` (2.11 `events.c`), then joins at the new wiphy's default power, before radiod's
  TX power lands: the window ADR-193 closes. The record alone cannot tell: a radiod restarted across a driver reload
  has no record, and a start that timed out (ADR-192) may have come up anyway. Reading the unit also shows the core a
  wpa_supplicant that died while its interface still exists.
- **The core already observes interfaces:** it plans `interface-gone` from the readings, so the action follows from
  state it holds.
- **`/state` mirrors the action set** (S3.01q): deciding it now keeps that wire enum from changing after it is fixed.

## Rejected alternatives
- **The shell's TX power action creates the interface on per-interface cards:** a hidden, card-dependent side effect.
- **Deciding in S3.02:** `/state`'s action enum (S3.01q) would change after it is fixed.
- **A stop before every interface creation, whatever the unit's state:** closes the window without a reading, but the
  core still could not see a wpa_supplicant that died.
- **Binding the units to the interface's device unit** (`BindsTo=`): reverses ADR-192 item 4.
- **Stopping a failed unit before an interface is created, or when its band should be down:** systemd's stop of a
  failed unit leaves it failed, so it changes nothing and a plan repeating it would never settle.

## Consequences
- skein-radio-core: the action, its reasons and its place in `plan::in_order`; the unit state in its readings and the
  stop it plans (PRs #754, #772); the restart of a dead unit and the stop of a down band's running one (#773, #771); the
  snapshots follow. S3.01m: the shell reads the units' state on every observe; a stop succeeds on a unit already
  inactive or failed and an interface already gone.
- S3.01q: `/state`'s actions include `create-interface`. S3.02: the shell's interface creation runs as this action.
