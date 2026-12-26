# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-power` (S2.09b; 08 §2.4, §4, ADR-108): skein-sim plays a node's power events on the
# testbed. A crash takes the node off the air at once and kills its container, which stays down; a
# node_down shuts it down first; a power-off leaves the node's namespace as the setup made it, with
# no radio and its EUD port down; a node_up makes its radios again, boots it, and puts it back on
# the air; a reboot is both. Script: sim-power.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  power = at: kind: node: ''
    [[events]]
    at_s = ${toString at}
    kind = "${kind}"
    node = ${toString node}
  '';
  # PROBE (#540 items 1 and 2, throwaway): node 1's EUD unplugged and plugged in again, a pair at
  # 40 s, away from any clear, then every 20 ms through node 7's crash clear (60.06-60.16 s) and
  # node 4's reboot clear (310.24-310.38 s): each request's wait for rtnl, if the release holds it.
  euds =
    times:
    pkgs.lib.concatImapStrings (
      i: at: power at (if pkgs.lib.mod i 2 == 1 then "eud_detach" else "eud_attach") 1
    ) times;
  # Nodes 1 (with an EUD), 4 and 7, 100 m apart in line: each hears its neighbours on both bands
  # (seed 1, `skein-sim check --links`).
  scenario = pkgs.writeText "sim-power.toml" ''
    name = "sim-power"
    duration_s = 3600
    seed = 1

    [settings]
    node.profile = "etsi"
    node.mounting = "ground"
    mesh.name = "a"

    [[nodes]]
    id = 1
    trajectory = { kind = "static", pos = [0.0, 0.0], height_m = 1.5 }
    eud = { attached = true }

    [[nodes]]
    id = 4
    trajectory = { kind = "static", pos = [100.0, 0.0], height_m = 1.5 }

    [[nodes]]
    id = 7
    trajectory = { kind = "static", pos = [200.0, 0.0], height_m = 1.5 }

    ${power 60 "crash" 7}
    ${power 90 "node_up" 7}
    ${power 180 "node_down" 1}
    ${power 210 "node_up" 1}
    ${power 310 "reboot" 4}
    ${euds [
      40
      40.5
    ]}
    ${euds [
      60.06
      60.08
      60.1
      60.12
      60.14
      60.16
    ]}
    ${euds [
      310.24
      310.26
      310.28
      310.3
      310.32
      310.34
      310.36
      310.38
    ]}
  '';
in
pkgs.testers.runNixOSTest {
  name = "sim-power";
  nodes.machine = {
    imports = [
      simhostModule
      ./simhost-size.nix
    ];
    skein.simhost = {
      enable = true;
      package = skeinSim;
      inherit nodeSystem;
    };
  };

  testScript = import ./script.nix ./sim-power.py {
    scenario = "${scenario}";
    node_state = "${./node_state.py}";
  };
}
