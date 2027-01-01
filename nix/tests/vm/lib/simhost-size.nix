# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The size of the simhost VM in the VM tests that run it: two of the runner's four vCPUs and 2 GiB of
# its 16 GB (ADR-106: each VM test has a runner of its own), for skein-sim, wmediumd and up to three
# node containers. NixOS's default is one vCPU and 1 GiB. simhost's own size comes with S2.15b (the
# nightly's) and S2.15c (a local run's).
_: {
  virtualisation = {
    cores = 2;
    memorySize = 2048;
  };
}
