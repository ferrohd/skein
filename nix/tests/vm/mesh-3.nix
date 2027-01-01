# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `mesh-3` (S2.03; 08 §4, ADR-100): skein-sim runs a 3-node scenario on simhost, and every
# node's static mesh forms both bands from its node.toml. The nodes stand in line, 150 m apart, and
# skein-sim sets every link from the link budget (ADR-105): node 1 reaches node 7 through node 4,
# and EUD 1 pings EUD 7. Script: mesh-3.py.
{
  pkgs,
  scenarioLib,
  simTest,
  nodeSystem,
}:
let
  # Every node ground, in the mesh "a": its mesh5 order starts on 132+136 (the golden vector of
  # tools/chan-seq-reference), not on the lowest pair. EUDs on the two ends of the chain.
  scenario = scenarioLib.file "mesh-3" {
    name = "mesh-3";
    duration_s = 3600;
    seed = 1;
    inherit (scenarioLib) settings;
    nodes = [
      (scenarioLib.withEud 1 0.0 0.0)
      (scenarioLib.static 4 150.0 0.0)
      (scenarioLib.withEud 7 300.0 0.0)
    ];
  };
in
pkgs.testers.runNixOSTest {
  name = "mesh-3";
  imports = [ (simTest nodeSystem) ];

  testScript = import ./lib/script.nix ./mesh-3.py {
    scenario = "${scenario}";
    nodes = [
      1
      4
      7
    ];
    node_state = "${./lib/node_state.py}";
    guest_files = "${./lib/guest_files.py}";
    journal = "${./lib/journal.py}";
  };
}
