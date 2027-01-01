# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-airtime` (S2.12a, S2.12b; 08 §2.6, §4, ADR-112, ADR-113): skein-sim accounts each
# frame's airtime from wmediumd's frame records into the run's `metrics/airtime.csv` and
# `channel.csv`, each data frame by what it carries. Two nodes, idle, then with floods, gossip,
# multicast and a probe flow, and no copy of a frame across bands (ADR-125); no `non-batman` frame,
# as the nodes send no IPv6 (ADR-180, S2.24). Script: sim-airtime.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  # Nodes 1 and 4, 100 m apart: both bands well above their peering thresholds (seed 1,
  # `skein-sim check --links`). mesh5 joins after its 60-s CAC, at about t = 55 s. Each node has an
  # EUD, for the probe flow at 115 s; the script sends the rest.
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
    eud = { attached = true }

    [[nodes]]
    id = 4
    trajectory = { kind = "static", pos = [100.0, 0.0], height_m = 1.5 }
    eud = { attached = true }

    [[traffic]]
    kind = "probe"
    name = "data"
    from = 1
    to = 4
    start_s = 115
    duration_s = 10

    # Judged when the test stops the run (ADR-127 item 6): the nodes send no IPv6 on their mesh
    # interfaces, so no frame on the air is `non-batman` (ADR-180 item 8, T35).
    [[assert]]
    name = "ipv4-only"
    metric = "frames"
    category = "non-batman"
    thresholds = ["max == 0"]
  '';
in
pkgs.testers.runNixOSTest {
  name = "sim-airtime";
  imports = [ ./lib/defaults.nix ];
  nodes.machine = {
    imports = [
      simhostModule
      ./lib/simhost-size.nix
    ];
    skein.simhost = {
      enable = true;
      package = skeinSim;
      inherit nodeSystem;
    };
  };

  testScript = import ./lib/script.nix ./sim-airtime.py {
    scenario = "${scenario}";
    guest_files = "${./lib/guest_files.py}";
    beacons = "${./lib/beacons.py}";
  };
}
