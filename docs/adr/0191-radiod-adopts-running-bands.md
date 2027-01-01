# ADR-191 A restarted radiod adopts the bands it finds running, proven by the configuration it rendered **[Amended by ADR-197: the core decides the adoption from the shell's reads; ADR-209: item 4, the directory is `/run/skein/radiod`; ADR-225: item 1, an adoption of radiod's own interface keeps the level radiod set on it; ADR-226: item 1, an adoption records the higher of radiod's own level and its shell's bound, or an unknown level]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** — (keeps ADR-186's premise that the mesh outlives radiod's restarts)
- **Issue / PR:** #706 (S3.01r)

## Decision
Owner decision of 2026-12-31.
1. **A band radiod has no record of is adopted** when all of these hold:
   - its `wpa_supplicant@<band>` unit is active;
   - its interface exists, with the band's MAC address on the band's wiphy;
   - once it has joined, its channel and width read back as the desired plan's;
   - its wpa_supplicant configuration file is byte-identical to the one radiod would render now;
   - the running wpa_supplicant reports the file's `id_str` (`GET_NETWORK <id> id_str`).

   Adopting gives skein-radio-core the record it would have after starting the band itself (`Applied::Started` with
   the plan, no TX power recorded), so the TX power reconciles from its read-back. A band that fails any check is
   stopped and started, as today.
2. **`id_str` proves the running process read that file:** a random token the shell draws for each configuration it
   writes and renders into it. It is not secret and says nothing about the passphrase.
3. **A band's configuration is written only while its unit is stopped:** inactive or failed, then the write, then the
   start. Nothing sends wpa_supplicant `SIGHUP` or `RECONFIGURE`, and the units have no `ExecReload`. A crash between
   the write and the start leaves the unit inactive, so the band is started, not adopted.
4. **The configuration directory survives radiod's restarts** (`RuntimeDirectoryPreserve=restart` on radiod's unit):
   without it every restart would find no file and fall back to stopping and starting.

## Why
- **ADR-186's premise:** wpa_supplicant runs in its own units so that the mesh outlives radiod's restarts, including a
  watchdog's restart of a radiod whose mesh was healthy (T27). Stopping and starting every band it finds, as
  skein-radio-core does today (`plan.rs`, `Unrecorded`), breaks the mesh on every restart.
- **The passphrase cannot be read back:** nl80211 reports no mesh ID for a mesh point and wpa_supplicant returns `*`
  for `sae_password` (hostap 2.12.2 `config.c`, `ctrl_iface.c`). The only record of what a band joined with is the file
  radiod rendered; rule 3 makes the file the process's configuration, and `id_str` turns that rule into an
  observation.
- **DFS:** in ETSI regions cfg80211 never expires a channel's available state (Linux 7.4 `mlme.c`, `reg.c`), and
  wpa_supplicant skips the CAC when every sub-channel is available (`src/ap/dfs.c`), so a restart repeats the CAC
  only after a driver reload, a regdomain change, in a non-ETSI profile, or when it interrupts a CAC. Adopting avoids
  even those cases' outage of mesh24.

## Rejected alternatives
- **Stop and start every band found** (today): a mesh outage on every radiod restart.
- **Adopt on the file comparison alone:** relies on rule 3 without observing it.
- **A record persisted across restarts** (in `/run`, keyed by the unit's invocation ID and a passphrase revision):
  more state and failure points, and a fingerprint of the passphrase would be a new secret-derived artefact.

## Consequences
- S3.04: the renderer writes `id_str`; the shell's write-only-while-stopped rule; units without `ExecReload`; the
  preserved directory; its VM test measures the ping loss across a radiod restart (by `systemctl restart` and by a
  watchdog abort), batman's primary interface before and after, and a restart during mesh5's CAC.
- S3.01m: the adoption check in the shell, handing the core an adopted band. skein-radio-core: a band is
  `Unrecorded` only when it was not adopted.
