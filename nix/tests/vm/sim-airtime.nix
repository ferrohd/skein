# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-airtime` (S2.12a; 08 §2.6, §4, ADR-112): skein-sim accounts each frame's airtime
# from wmediumd's frame records into the run's `metrics/airtime.csv` and `channel.csv`. Two idle
# nodes: their beacons, batman's broadcasts and ELP probes, each frame's airtime worked out by
# hand. Script: sim-airtime.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  # Nodes 1 and 4, 100 m apart: both bands well above their peering thresholds (seed 1,
  # `skein-sim check --links`). mesh5 joins after its 60-s CAC, at about t = 55 s. No traffic.
  scenario = pkgs.writeText "sim-airtime.toml" ''
    name = "sim-airtime"
    duration_s = 3600
    seed = 1

    [settings]
    node.profile = "etsi"
    node.mounting = "ground"
    mesh.name = "a"

    [[nodes]]
    id = 1
    trajectory = { kind = "static", pos = [0.0, 0.0], height_m = 1.5 }

    [[nodes]]
    id = 4
    trajectory = { kind = "static", pos = [100.0, 0.0], height_m = 1.5 }
  '';
in
pkgs.testers.runNixOSTest {
  name = "sim-airtime";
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

  testScript = import ./script.nix ./sim-airtime.py {
    scenario = "${scenario}";
  };
}
