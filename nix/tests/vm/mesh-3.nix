# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `mesh-3` (S2.03; 08 §4, ADR-100): skein-sim runs a 3-node scenario on simhost, and every
# node's static mesh forms both bands from its node.toml. With link 1–7 cut over wmediumd's wserver
# socket (every link starts at wmediumd's default SNR until S2.08), node 1 reaches node 7 through
# node 4, and EUD 1 pings EUD 7. Script: mesh-3.py; wserver client: wserver.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  node = id: x: extra: ''
    [[nodes]]
    id = ${toString id}
    trajectory = { kind = "static", pos = [${x}, 0.0], height_m = 1.5 }
    ${extra}
  '';
  # Every node ground, in the mesh "a": its mesh5 order starts on 132+136 (the golden vector of
  # tools/chan-seq-reference), not on the lowest pair. EUDs on the two ends of the chain.
  scenario = pkgs.writeText "mesh-3.toml" ''
    name = "mesh-3"
    duration_s = 3600
    seed = 1

    [settings]
    node.profile = "etsi"
    node.mounting = "ground"
    mesh.name = "a"

    ${node 1 "0.0" "eud = { attached = true }"}
    ${node 4 "150.0" ""}
    ${node 7 "300.0" "eud = { attached = true }"}
  '';
in
pkgs.testers.runNixOSTest {
  name = "mesh-3";
  nodes.machine = {
    imports = [ simhostModule ];
    skein.simhost = {
      enable = true;
      package = skeinSim;
      inherit nodeSystem;
    };
    # wserver.py.
    environment.systemPackages = [ pkgs.python3 ];
  };

  testScript = import ./script.nix ./mesh-3.py {
    scenario = "${scenario}";
    wserver = "${./wserver.py}";
    nodes = [
      1
      4
      7
    ];
  };
}
