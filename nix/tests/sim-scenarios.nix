# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check `sim-scenarios` (S2.14a; 08 §2.5, ADR-187): every scenario of the library (sim/scenarios) loads
# with the sim node's own checks at each of its sizes and stands as its comments say, by the link
# budget `skein-sim check --links` prints; no VM, no run. Script: sim-scenarios.py.
{
  pkgs,
  skeinSim,
  simNode,
}:
let
  etc = simNode.config.environment.etc;
  # What `skein-sim check --node-config` reads: the sim node's own defaults and profile data, not
  # its whole system.
  nodeConfig = pkgs.linkFarm "sim-node-config" [
    {
      name = "defaults.toml";
      path = etc."skein/defaults.toml".source;
    }
    {
      name = "profiles.json";
      path = etc."skein/profiles.json".source;
    }
  ];
in
pkgs.runCommand "sim-scenarios"
  {
    nativeBuildInputs = [
      skeinSim
      pkgs.python3
    ];
  }
  ''
    python3 ${./sim-scenarios.py} ${../../sim/scenarios} ${nodeConfig}
    touch $out
  ''
