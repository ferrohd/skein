# ADR-209 radiod's wpa_supplicant files: configurations in `/run/skein/radiod`, a shared control directory kept, `scan_freq`, a 16-byte `id_str`

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-191 item 4 (which directory survives radiod's restarts) and 04 §4.1 (the
  configuration path, `scan_freq`, `id_str`)
- **Issue / PR:** #47 (S3.04; S3.04d, #827), #659 (S3.01m)

## Decision
Owner decision of 2026-12-31; item 1's mode and owner from the owner's follow-up answers (2026-12-31/2027-01-01).
1. **`/run/skein` comes from a tmpfiles rule,** `0755 root root`, as the static mesh's `RuntimeDirectory` makes it
   today (systemd's default `RuntimeDirectoryMode=` for a unit that runs as root): no new value. No unit declares it
   as its `RuntimeDirectory`. radiod's unit declares `RuntimeDirectory=skein/radiod` with
   `RuntimeDirectoryPreserve=restart`, so the bands' configurations are `/run/skein/radiod/wpa_supplicant-<band>.conf`.
   radiod's API socket stays where 07 §7 puts it, `/run/skein/radiod.sock`.
2. **The `wpa_supplicant@` template keeps `ctrl_interface=/run/wpa_supplicant`** (04 §4.1), with
   `RuntimeDirectory=wpa_supplicant` and `RuntimeDirectoryPreserve=yes`.
3. **`scan_freq=<the plan's frequency in MHz>` on both bands,** in each network block: `2412` on `mesh24`, the hashed
   pair's primary on `mesh5`.
4. **`id_str` (ADR-191 item 2's token) is 16 bytes from `getrandom`,** written as 32 lowercase hex characters,
   `id_str="<hex>"` in the network block. The shell draws the bytes; the renderer writes them.

## Why
- **A shared runtime directory dies with any unit that declares it:** systemd removes a unit's `RuntimeDirectory`
  when that unit stops, unless `RuntimeDirectoryPreserve=` keeps it (systemd.exec(5), systemd 262), with no exception
  for a directory another running unit declares too. The static mesh declares `RuntimeDirectory=skein` today
  (`nix/modules/skein/platform/sim-static-mesh.nix:77`), so its stop would delete radiod's files, and the adoption
  would fall back to stopping and starting the bands at radiod's next start (ADR-191). Only radiod's own subdirectory
  goes when radiod stops, whatever other units do. `restart` keeps it across an automatic or a manual restart
  (ADR-191 item 4).
- **The control directory:** both instances share `/run/wpa_supplicant`. With `RuntimeDirectoryPreserve=yes` a stop
  of `@mesh5` leaves `@mesh24`'s socket in place; wpa_supplicant removes its own socket when it exits (hostap 2.12.2
  `wpa_supplicant/ctrl_iface_unix.c:870`).
- **`scan_freq`:** before a join wpa_supplicant scans 2.4, 5 and 6 GHz, about 5 s (#377). `scan_freq` is a network
  field that limits the scan to the frequencies listed (hostap 2.12.2 `wpa_supplicant/config.c:2724`,
  `wpa_supplicant.conf:1035-1039`); each band's mesh uses one known frequency.
- **`id_str`:** a network field held as a string (`config.c:2829`); hex needs no escaping between the quotes, and 128
  random bits do not repeat by chance across the files a node writes.

## Rejected alternatives
- **04 §4.1's `/run/skein/wpa_supplicant-<band>.conf`, with a rule that no other unit declares `skein`:** nothing
  enforces the rule, and a unit added later would break the adoption silently.
- **Every unit keeps `RuntimeDirectory=skein` with `RuntimeDirectoryPreserve=yes`:** systemd also gives the directory
  to each unit's `User=` (systemd.exec(5)), which breaks the unprivileged daemons that follow.
- **radiod's socket inside `/run/skein/radiod`:** against 07 §7's `/run/skein/<svc>.sock`, which every client uses.
- **A control directory per instance** (`RuntimeDirectory=wpa_supplicant/%i`): 04 §4.1's `ctrl_interface` changes for
  no gain. **A tmpfiles control directory:** amends ADR-186 item 1.
- **`scan_freq` on `mesh5` only, or nowhere:** `mesh24`'s join waits for the same scan.
- **An 8-byte token, or UUID text:** a shorter token saves nothing that matters, and a UUID's dashes and version field
  are a format with no use here.

## Consequences
- S3.04d (ADR-208, #827): the tmpfiles rule (`d /run/skein 0755 root root`), the static mesh's
  `RuntimeDirectory=skein` dropped, and the template with item 1's configuration path and item 2's control directory.
- S3.04: radiod's `RuntimeDirectory=skein/radiod`; a stop of radiod's unit (not a restart) removes its files, and its
  next start stops and starts the bands (ADR-191). The renderer writes `scan_freq` and `id_str`.
- 04 §4.1's example configurations; 07 §7.6. ADR-191 marked.
