# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiment `sim-library` (S2.14a; 08 §2.5, ADR-187): every scenario of the library runs at 5
# nodes, one after the other (about 45 min); each run's directory, its verdicts and what the
# scenario measures without judging it are kept. Too long for `nix flake check`: the check
# `sim-scenarios` loads the files there, and the nightly (S2.16) runs them at 20 nodes. Script:
# sim-library.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
  size ? 5,
  # The library; another directory runs a subset or a changed copy, e.g. a planted bug.
  scenarios ? ../../../../sim/scenarios,
}:
let
  inherit (pkgs) lib;
in
pkgs.testers.runNixOSTest {
  name = "sim-library";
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
    # Five node containers: sim-band-gain (#385) held four in 4 cores and 3 GiB.
    virtualisation = {
      cores = lib.mkForce 4;
      memorySize = lib.mkForce 4096;
    };
  };

  testScript = import ../lib/script.nix ./sim-library.py {
    inherit size;
    scenarios = "${scenarios}";
    guest_files = "${../lib/guest_files.py}";
  };
}
