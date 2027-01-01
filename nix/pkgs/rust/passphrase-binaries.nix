# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# ADR-190 item 9 as amended by ADR-198 item 5: the binaries that may contain skein-passphrase, the mesh passphrase's
# code (checks.passphrase-binaries, policy.nix); a planned one may be listed before it exists, a crate that is no binary or holds
# no passphrase may not. A binary that needs it joins here in its PR, with its reason.
[
  # ADR-076 item 3: reads the passphrase file and renders wpa_supplicant's configuration with it.
  "skein-radiod"
  # ADR-190 item 9: reads it, without the validator.
  "skein-gossipd"
  # 07 §6.3: the simulator provisions its nodes and checks their configurations with the validator.
  "skein-sim"
  # ADR-100: radiod's stand-in on the sim nodes, which renders the passphrase as radiod will; S3.04 removes it.
  "skein-static-mesh"
  # ADR-190 item 9: uses the validator; ADR-198 item 5: a client of skein-api, which compiles the validator.
  "skein-dashboard"
]
