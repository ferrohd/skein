# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-links` (S2.08; 08 §2.3, ADR-105): skein-sim sets every link in wmediumd from the link
# budget before the containers boot, with each radio's card_max read over nl80211, and the links
# follow the nodes as they move; once mesh5 runs, hwsim refuses no copy, as wmediumd's
# configuration cuts the pairs of a band that is down (ADR-130). Script: sim-links.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  # Node 7's route: 200 m east of geo_origin to 2.2 km east and back, on the line y = 0
  # (`CartConvert -r -l 45 9 0`, GeographicLib).
  route = pkgs.writeText "route.geojson" ''
    {"type": "LineString", "coordinates": [[9.00253656344774, 44.99999997183109], [9.02790219573765, 44.99999659156388], [9.00253656344774, 44.99999997183109]]}
  '';
  # Seed 1 (`skein-sim check --links --at`): 1–4 above both bands' peering thresholds; 4–7 at
  # 27 dB until node 7 leaves at t = 60 s, below wmediumd's CCA threshold from t ≈ 76 s to 140 s,
  # and back at 27 dB from t = 156 s.
  text = pkgs.writeText "scenario.toml" ''
    name = "sim-links"
    duration_s = 3600
    seed = 1
    geo_origin = { lat_deg = 45.0, lon_deg = 9.0 }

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

    [[nodes]]
    id = 7
    trajectory = { kind = "route", file = "route.geojson", speed_kmh = 150, offset_s = 60, height_m = 1.5 }
    [nodes.settings]
    node.mounting = "uas"
  '';
  # The route resolves against the scenario's directory.
  scenario = pkgs.linkFarm "sim-links" [
    {
      name = "scenario.toml";
      path = text;
    }
    {
      name = "route.geojson";
      path = route;
    }
  ];
in
pkgs.testers.runNixOSTest {
  name = "sim-links";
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

  testScript = import ./lib/script.nix ./sim-links.py {
    scenario = "${scenario}/scenario.toml";
    nodeConfig = "${nodeSystem}/etc/skein";
  };
}
