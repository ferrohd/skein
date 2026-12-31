# ADR-197 skein-radio-core decides a band's adoption from what the shell read

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-191's Consequences ("the adoption check in the shell": the shell reads, the core
  decides)
- **Issue / PR:** #706 (S3.01r), found in its PR #757

## Decision
Owner decision of 2026-12-31.
1. **The core decides:** once the wpa_supplicant renderer is in skein-radio-core (S3.04), ADR-191's checks are one pure
   function of the core over what the shell read: the unit's state, the interface's MAC address and wiphy, the channel
   and width once joined, the configuration file's bytes and the `id_str` wpa_supplicant reports. It compares the file
   with the one it renders from the desired plan and the file's `id_str`.
2. **The only way to an adoption:** that function is the only constructor of the core's `Adopted` proof.
3. **The shell reads:** the file, the control socket's `GET_NETWORK`, the unit and nl80211; it draws each file's
   `id_str` (ADR-191 item 2) and hands the reads to the core.
4. **Until S3.04,** `Adopted`'s constructor is public and documented as the shell's to call (PR #757).

## Why
- **Decision logic is the core's** (ADR-175): the comparison is tested without I/O, on recorded reads.
- **Both sides are in the core from S3.04:** the file it would render and the file the shell read.
- **No adoption without the checks:** a shell cannot skip one, because it cannot build the proof.

## Rejected alternatives
- **Proof types from the adapters' reads, compared in the shell** (ADR-191's Consequences as written): the decision
  would sit in the shell, against ADR-175.

## Consequences
- S3.04: the adoption check in the core, `Adopted`'s constructor sealed to it. S3.01m: the shell's reads.
