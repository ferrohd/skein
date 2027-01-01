# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-power` (S2.09b; 08 §2.4, §4, ADR-108): skein-sim plays a node's power events on the
# testbed. A crash takes the node off the air at once and kills its container, which stays down; a
# node_down shuts it down first; a power-off leaves the node's namespace as the setup made it, with
# no radio and its EUD port down; a node_up makes its radios again, boots it, and puts it back on
# the air; a reboot is both. The run's memory shows the same: no row of a container while it is
# stopped (S2.15a, ADR-223). Script: sim-power.py.
{
  pkgs,
  scenarioLib,
  simTest,
  nodeSystem,
}:
let
  # The power events, in the scenario and in the script's params: the stretches a node is on the air
  # in end when its next one is due.
  events = [
    {
      at = 60;
      kind = "crash";
      node = 7;
    }
    {
      at = 90;
      kind = "node_up";
      node = 7;
    }
    {
      at = 180;
      kind = "node_down";
      node = 1;
    }
    {
      at = 210;
      kind = "node_up";
      node = 1;
    }
    {
      at = 310;
      kind = "reboot";
      node = 4;
    }
  ];
  # Nodes 1 (with an EUD), 4 and 7, 100 m apart in line: each hears its neighbours on both bands
  # (seed 1, `skein-sim check --links`).
  scenario = scenarioLib.file "sim-power" {
    name = "sim-power";
    duration_s = 3600;
    seed = 1;
    inherit (scenarioLib) settings;
    nodes = [
      (scenarioLib.withEud 1 0.0 0.0)
      (scenarioLib.static 4 100.0 0.0)
      (scenarioLib.static 7 200.0 0.0)
    ];
    events = map (power: scenarioLib.event power.at power.kind { inherit (power) node; }) events;
  };
in
pkgs.testers.runNixOSTest {
  name = "sim-power";
  imports = [ (simTest nodeSystem) ];

  testScript = import ./lib/script.nix ./sim-power.py {
    scenario = "${scenario}";
    node_state = "${./lib/node_state.py}";
    guest_files = "${./lib/guest_files.py}";
    journal = "${./lib/journal.py}";
    power = events;
  };
}
