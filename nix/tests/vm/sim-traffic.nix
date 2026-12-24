# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-traffic` (S2.10a; 08 §2.4, §2.6, §4, ADR-110): skein-sim runs a scenario's flows
# between the EUDs of two nodes, a probe, TCP bulk and UDP bulk, and writes what each measured into
# the run's directory; a cut of their link shows as a gap in the probe's arrivals. Script:
# sim-traffic.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  # Nodes 1 and 4, 100 m apart, each with an EUD: both bands well above their peering thresholds
  # (seed 1, `skein-sim check --links`). The flows start at 40 s, once the EUDs reach each other:
  # bridge loop avoidance holds back broadcasts, ARP included, for about 30 s after bat0 starts
  # (#164).
  scenario = pkgs.writeText "sim-traffic.toml" ''
    name = "sim-traffic"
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
    name = "reroute"
    from = 1
    to = 4
    start_s = 40
    duration_s = 60

    [[traffic]]
    kind = "bulk"
    name = "download"
    from = 4
    to = 1
    start_s = 40
    duration_s = 30

    [[traffic]]
    kind = "bulk"
    name = "upload"
    from = 1
    to = 4
    protocol = "udp"
    rate_mbps = 2
    size_b = 1200
    start_s = 40
    duration_s = 20

    [[traffic]]
    kind = "tcp_tls"
    from = 1
    to = 4

    [[events]]
    at_s = 75
    kind = "link_cut"
    nodes = [1, 4]

    [[events]]
    at_s = 85
    kind = "link_restore"
    nodes = [1, 4]
  '';
in
pkgs.testers.runNixOSTest {
  name = "sim-traffic";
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

  testScript = import ./script.nix ./sim-traffic.py {
    scenario = "${scenario}";
  };
}
