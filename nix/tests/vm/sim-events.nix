# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-events` (S2.09a; 08 §2.4, §4, ADR-107): skein-sim plays a scenario's events on the
# testbed, each at its time from the run's t = 0, and logs each: a link degraded, a jammer near one
# receiver, an EUD unplugged and plugged in again, the uplink placeholders, a link cut and restored,
# and radar on a node's mesh5, which stays on that node (ADR-109). Script: sim-events.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  event = at: kind: fields: ''
    [[events]]
    at_s = ${toString at}
    kind = "${kind}"
    ${fields}
  '';
  # Node 1, a gateway with an EUD, and node 4, 100 m away: both bands well above their peering
  # thresholds (seed 1, `skein-sim check --links`). mesh5 joins after its 60-s CAC, at about t = 55 s.
  scenario = pkgs.writeText "sim-events.toml" ''
    name = "sim-events"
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
    [nodes.settings]
    gateway.uplink_enabled = true

    [[nodes]]
    id = 4
    trajectory = { kind = "static", pos = [100.0, 0.0], height_m = 1.5 }

    ${event 20 "link_degrade" ''
      nodes = [1, 4]
      band = "mesh24"
      attenuation_db = 10''}
    ${event 30 "link_restore" ''
      nodes = [1, 4]
      band = "mesh24"''}
    ${event 30 "jam_band" ''
      node = 1
      band = "mesh24"
      interference_dbm = -81
      duration_s = 15''}
    ${event 50 "eud_detach" "node = 1"}
    ${event 60 "eud_attach" "node = 1"}
    ${event 65 "uplink_unreachable" "node = 1"}
    ${event 66 "uplink_down" "node = 1"}
    ${event 67 "uplink_up" "node = 1"}
    ${event 75 "link_cut" "nodes = [4, 1]"}
    ${event 90 "link_restore" "nodes = [1, 4]"}
    ${event 105 "radar" "node = 4"}
  '';
in
pkgs.testers.runNixOSTest {
  name = "sim-events";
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

  testScript = import ./script.nix ./sim-events.py {
    scenario = "${scenario}";
    nodeConfig = "${nodeSystem}/etc/skein";
  };
}
