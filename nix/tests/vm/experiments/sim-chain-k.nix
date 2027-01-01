# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiment `sim-chain-k` (S2.14b, ADR-195; T2, ADR-173): the library's chain-k comparison
# (sim/comparisons/chain-k.toml), dual band against `mesh24` alone on a chain of `size` − 1 hops,
# each variant once per seed, the variants taking turns, then `skein-sim compare`. Its verdict is
# recorded, not asserted: T2 is measured until S9.03 reports it, and the emulated throughput can be
# bound by simhost's CPU rather than the medium. It replaces `sim-band-gain` (#385), whose chain it
# runs from the library's files instead of text of its own. The runs' directories, their journals
# and the comparison's report go into $out/sim-chain-k/. Script: sim-chain-k.py. Not in
# `nix flake check` (about 30 min at 5 nodes): an experiment, `experiments.sim-chain-k`, run by its
# driver, which keeps $out whatever the result (nix/flake/experiments.nix).
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
  # The chain's nodes, 3 to 9 (k = 2 to 8, ADR-195).
  size ? 5,
  # The seeds each variant runs with: ADR-173's three pairs at least.
  seeds ? [
    1
    2
    3
  ],
}:
let
  inherit (pkgs) lib;
in
assert lib.assertMsg (size >= 3 && size <= 9) "sim-chain-k: a chain of 3 to 9 nodes (ADR-195)";
pkgs.testers.runNixOSTest {
  name = "sim-chain-k";
  imports = [ ../lib/defaults.nix ];
  nodes.machine = {
    imports = [
      simhostModule
      ../lib/simhost-size.nix
    ];
    skein.simhost = {
      enable = true;
      package = skeinSim;
      inherit nodeSystem;
    };
    # Up to nine node containers and the flow: sim-library holds five in 4 cores and 4 GiB.
    virtualisation = {
      cores = lib.mkForce 4;
      memorySize = lib.mkForce (if size > 5 then 6144 else 4096);
    };
  };

  testScript = import ../lib/script.nix ./sim-chain-k.py {
    inherit size seeds;
    # The library's files, scenarios and comparisons side by side, as the comparison names them.
    sim = "${../../../../sim}";
    guest_files = "${../lib/guest_files.py}";
  };
}
