# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiment `sim-scale` (S2.15a, ADR-223): the library's `typical` and `dense` at each of `sizes`
# nodes, one run after the other, in a simhost of `cores` vCPUs and `memory` MiB; each run's
# directory, its journal, and a summary of what it used: the boots against the container
# template's minute, each node's memory and simhost's, and the CPU's pressure. Too long for
# `nix flake check` (about 15 min at 5 and 20 nodes): an experiment, `experiments.sim-scale`, run by
# its driver, which keeps $out whatever the result (nix/flake/experiments.nix). Script:
# sim-scale.py.
{
  pkgs,
  lib,
  simTest,
  nodeSystem,
  # The sizes, one after the other in one VM: a pull request's experiment's and the nightly's
  # (08 §2.5, ADR-187); 50 is S2.15c's, in a simhost of the plan's local size (08 §2.1).
  sizes ? [
    5
    20
  ],
  # The nightly's runner, a public repository's GitHub-hosted one: 4 vCPU (12 §3); its memory
  # budget, 12 GB (08 §1), in MiB: 12e9 / 2^20, rounded down, so no reading of "GB" exceeds it.
  cores ? 4,
  memory ? 11444,
  # The scenarios that bound what a node holds of its peers: K ≤ 8, and K ≈ 20 with CoT from
  # every EUD (ADR-223 item 6).
  names ? [
    "typical"
    "dense"
  ],
  # The library; another directory runs a changed copy.
  scenarios ? ../../../../sim/scenarios,
}:
pkgs.testers.runNixOSTest {
  name = "sim-scale";
  imports = [ (simTest nodeSystem) ];
  nodes.machine = {
    virtualisation = {
      cores = lib.mkForce cores;
      memorySize = lib.mkForce memory;
      # The containers' roots, their journals in them (ADR-098), are on this disk: 1 GiB by
      # default (nixos/modules/virtualisation/qemu-vm.nix), which no run should fill before its
      # memory is measured. The image grows as it is written, so a larger one costs nothing more.
      diskSize = 8192;
    };
  };

  testScript = import ../lib/script.nix ./sim-scale.py {
    inherit
      sizes
      cores
      memory
      names
      ;
    scenarios = "${scenarios}";
    guest_files = "${../lib/guest_files.py}";
  };
}
