# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-routes` (S2.13c; 08 §2.4, §4, ADR-133): skein-sim judges a run's routing asserts by
# its nodes' best routes (`metrics/originators.csv`) and its events: three nodes in a triangle form
# their tables; a cut of link 4–7, the strongest, makes the routes over it switch through node 1,
# and its restore brings them back; a crash of node 1 while the link is cut leaves them nowhere to
# go, which breaks the assert built to fail. Script: sim-routes.py.
{
  pkgs,
  scenarioLib,
  simTest,
  nodeSystem,
}:
let
  inherit (scenarioLib) event;
  # Nodes 1, 4 and 7, 100 m from each other; their links' shadowing differs (seed 1, `skein-sim
  # check --links`): 4–7 is the strongest (SNR 24 dB on mesh5, 27 dB on mesh24), 1–4 next (19,
  # 23), 1–7 the weakest (12, 18), so 4 and 7 route to each other directly. The run ends by itself.
  scenarioWith = asserts: {
    name = "sim-routes";
    duration_s = 260;
    seed = 1;
    inherit (scenarioLib) settings;
    nodes = [
      (scenarioLib.static 1 0.0 0.0)
      (scenarioLib.static 4 100.0 0.0)
      (scenarioLib.static 7 50.0 86.6)
    ];
    events = [
      (event 100 "link_cut" {
        nodes = [
          4
          7
        ];
      })
      (event 160 "link_restore" {
        nodes = [
          4
          7
        ];
      })
      (event 200 "link_cut" {
        nodes = [
          4
          7
        ];
      })
      (event 230 "crash" { node = 1; })
    ];
    "assert" = asserts;
  };
  # T1's bound for formation; a cut's switch has room under CI's load (a run on 2026-12-24: tables
  # whole after 7 s, switches 5–6 s after each cut).
  holding = [
    {
      name = "formed";
      metric = "formation_s";
      thresholds = [ "max <= 30" ];
    }
    {
      name = "cut-switches";
      metric = "route_switch_s";
      event = "link_cut";
      thresholds = [
        "max < 30"
        "count >= 4"
      ];
    }
    {
      name = "route-4-to-7";
      metric = "route_changes_per_min";
      node = 4;
      originator = 7;
      thresholds = [ "max > 0" ];
    }
    {
      name = "no-loops";
      metric = "looped";
      thresholds = [ "rate == 0" ];
    }
  ];
  # Node 1's crash leaves the routes between 4 and 7, which went through it, nowhere to go.
  failing = [
    {
      name = "crash-switches";
      metric = "route_switch_s";
      event = "crash";
      thresholds = [ "max < 30" ];
    }
  ];
in
pkgs.testers.runNixOSTest {
  name = "sim-routes";
  imports = [ (simTest nodeSystem) ];

  testScript = import ./lib/script.nix ./sim-routes.py {
    scenario = "${scenarioLib.file "sim-routes" (scenarioWith (holding ++ failing))}";
    guest_files = "${./lib/guest_files.py}";
  };
}
