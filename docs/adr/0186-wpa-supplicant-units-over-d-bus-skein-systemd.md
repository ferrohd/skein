# ADR-186 radiod runs the `wpa_supplicant@` units over D-Bus through `skein-systemd`; its control-socket adapter stays in radiod until linkd uses it **[Amended by ADR-195: item 2, tokio's `time` for the job wait's bound]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-097 (skein-sim's systemd proxy becomes the shared crate `skein-systemd`)
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.04a

## Decision
Owner decisions of 2026-12-30.
1. **wpa_supplicant runs as `wpa_supplicant@<band>` units,** declared by `radios.nix` (the configuration path,
   `RuntimeDirectory` for the control directories, `Restart=on-failure`), as 03 §5 and 04 §4.4 describe. radiod
   writes a band's configuration, then starts, restarts or stops its unit over D-Bus and waits for the job's result.
2. **skein-sim's systemd client becomes `skein-systemd`,** a crate of its own in layer 2 (ADR-176):
   - it holds the generic part of `crates/skein-sim/src/testbed/systemd.rs`: the proxy of systemd1's manager, the
     job wait and the job results, with a validated unit name in place of skein-sim's `Unit`;
   - skein-sim keeps its units and machined;
   - its dependency list: `zbus`, `futures`, `strum`, `thiserror`, `skein-common`;
   - it moves by seal and move (S3.04b), then narrow (S3.04c), before S3.04: radiod is its second consumer.
3. **The control-socket adapter** is a sealed module of radiod's shell, with no inbound `use crate::`: the client, and
   the pure parser of `MESH-PEER-CONNECTED`, `MESH-PEER-DISCONNECTED` and the other events. radio-core sees vocabulary
   events (ADR-175 item 6). S4.07c moves it into `skein-wpa` when linkd uses it.

## Why
- **A supplicant outlives radiod's restarts,** so the mesh stays up, and a restarted radiod observes the units' state
  and plans from it (ADR-175 item 4, ADR-183). As radiod's child processes, the supplicants would die with every
  restart of radiod under systemd's default `KillMode=control-group` (systemd.kill(5),
  https://www.freedesktop.org/software/systemd/man/latest/systemd.kill.html).
- **systemd already does the rest:** restart limits, logs and sandboxing are systemd's, and job results are typed
  (ADR-097).
- **The client exists:** skein-sim's systemd client is written and tested (ADR-097); radiod's own copy would
  duplicate the job wait.
- **The adapter:** AGENTS.md's second-consumer rule, with linkd from S4.07c.

## Rejected alternatives
- **Child processes radiod supervises** (`tokio::process`): killed with radiod; own restart limits and log capture;
  03 §5's start order changes.
- **The units through `systemctl`:** exit codes and text instead of job results and errors, ADR-097's rejected
  alternative.
- **radiod's own D-Bus proxy:** two copies of the job wait. **`skein-wpa` from S3.04:** a crate with one consumer for
  a milestone.

## Consequences
- 12 §5: S3.04 runs the units over D-Bus through skein-systemd; new rows S3.04b and S3.04c; S4.07c moves the adapter.
- 07 §6.3: a `skein-systemd` row. ADR-097 marked **[Amended by ADR-186]**.
- radiod's tree gains zbus (12 crates, ADR-097); its tests use a fake unit port. The node image runs the system bus
  (NixOS's default `services.dbus`), which S3.04's VM test exercises.
