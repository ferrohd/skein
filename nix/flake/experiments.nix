# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiments (08 §4): VM tests that are no checks, too long for `nix flake check`, as
# `legacyPackages.<system>.experiments`. No job builds them; CI evaluates them (ci.nix,
# `flake-outputs`), so a change that breaks one fails CI. x86_64-linux only, as the VM checks
# (checks.nix): aarch64 runners have no KVM, and aarch64's experiments took a quarter of
# `flake-outputs`' evaluation (10.1 s with them, 7.4 s without, local, 2026-12-26). Run one by
# its driver, which keeps its output whatever the result, in a fresh XDG_RUNTIME_DIR: the driver
# passes files out through $XDG_RUNTIME_DIR/shared-xchg ($TMPDIR/shared-xchg only where
# XDG_RUNTIME_DIR is unset) and keeps it between runs, so a later run nests its output in an
# earlier run's, which then reads as its own (#563):
#   nix build .#experiments.sim-reboot.driver -o sim-reboot && XDG_RUNTIME_DIR=$(mktemp -d) sim-reboot/bin/nixos-test-driver -o DIR
# or with other arguments (`callTest` gives each its `.override`, nix/flake/tests.nix), e.g. one cycle:
#   nix build --impure -o sim-reboot --expr '((builtins.getFlake (toString ./.)).legacyPackages.x86_64-linux.experiments.sim-reboot.override { cycles = [ "lost-close" ]; }).driver'
{ lib, ... }:
{
  perSystem =
    { callTest, system, ... }:
    {
      # One per file of nix/tests/vm/experiments (ADR-221 item 5), each a VM test that records
      # rather than judges; their files say what they measure:
      # - sim-reboot (#278): node 4's neighbours peer with its new instance again after a reboot, a
      #   crash or a lost CLOSE, each cycle's outcome recorded with the static mesh's debug log. It
      #   becomes a check with #278's fix and a reproducer of the path that fails.
      # - sim-bcast-restart (#420, S2.28): which of a rebooted node's broadcasts its neighbours drop,
      #   and why (batman's broadcast window, its reset protection, BLA's hold); evidence for #421
      #   (S3.06b) and #164.
      # - sim-chain-k (S2.14b, ADR-195, ADR-173): the library's chain-k comparison, T2's dual band
      #   against mesh24 alone on a chain of `size` - 1 hops (5 nodes by default), each variant once
      #   per seed; the verdict recorded. It replaces sim-band-gain (#385).
      # - sim-library (S2.14a, ADR-187): every scenario of the library (sim/scenarios) at 5 nodes,
      #   about 45 min, its verdicts and what it measures; `size` runs the scalable ones at another
      #   size, `scenarios` another directory.
      # - sim-scale (S2.15a, ADR-223): `typical` and `dense` at 5 and 20 nodes in the nightly runner's
      #   vCPUs and memory budget, what each run used summarised: the boots against the container
      #   template's minute, each node's memory, simhost's, the CPU's pressure; `sizes`, `cores` and
      #   `memory` run others.
      # - medium-backlog (#408): a dead link backs up wmediumd's medium; each run's files, hwsim's
      #   counters and a summary, for the fix to be judged by.
      legacyPackages.experiments = lib.optionalAttrs (system == "x86_64-linux") (
        lib.packagesFromDirectoryRecursive {
          callPackage = callTest;
          directory = ../tests/vm/experiments;
        }
      );
    };
}
