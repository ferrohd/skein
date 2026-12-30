# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiment `sim-band-gain` (#385, ADR-173): a small T2 (08 §3) made with `skein-sim compare`.
# Four nodes 50 m apart in line, each link but a neighbour's cut on both bands from t = 0, so a
# TCP bulk flow from node 1's EUD to node 4's crosses three hops; dual band (`ground`) against
# `mesh24` alone (`uas`: 05 §2, at a ground node's limit, 05 §3.2), the only single band a scenario
# can express (ADR-077). Each variant runs once per seed, the variants taking turns, and the runs
# are compared: the median throughput's ratio of dual band to `mesh24` against T2's 1.5. Its
# verdict is recorded, not asserted: the emulated throughput can be bound by simhost's CPU rather
# than the medium (S9.03 makes T2's report). The runs' directories, their journals, and the
# comparison's report go into $out/sim-band-gain/. Script: sim-band-gain.py. Not in
# `nix flake check` (about 25 min): an experiment, `experiments.sim-band-gain`, run by its driver,
# which keeps $out whatever the result (nix/flake/experiments.nix).
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
  # The seeds each variant runs with: ADR-173's three pairs at least.
  seeds ? [
    1
    2
    3
  ],
}:
let
  inherit (pkgs) lib;
  # Without shadowing (08 §2.2's placeholders otherwise), the links follow the distance alone, so a
  # seed draws nothing of the chain and the runs of a seed differ by what the emulation varies.
  # `skein-sim check --links`, 2026-12-30: neighbours at 25 dB on mesh24 and 19 dB on mesh5; two
  # hops at 16 and 9 dB, which the cuts take out.
  spacing = 50;
  node = id: eud: ''
    [[nodes]]
    id = ${toString id}
    trajectory = { kind = "static", pos = [${toString ((id - 1) * spacing)}.0, 0.0], height_m = 1.5 }
    ${lib.optionalString eud "eud = { attached = true }"}
  '';
  cut = a: b: ''
    [[events]]
    at_s = 0
    kind = "link_cut"
    nodes = [${toString a}, ${toString b}]
  '';
  # As sim-traffic: the flows start after bridge loop avoidance lets ARP through (#164), and here
  # after mesh5's 60-s CAC too; the window leaves TCP's start and end out.
  scenario =
    variant: mounting: seed:
    pkgs.writeText "band-gain-${variant}-${toString seed}.toml" ''
      name = "band-gain-${variant}"
      duration_s = 155
      seed = ${toString seed}

      [settings]
      node.profile = "etsi"
      node.mounting = "${mounting}"
      mesh.name = "a"

      [bands.mesh24]
      shadowing_db = 0
      [bands.mesh5]
      shadowing_db = 0

      ${node 1 true}${node 2 false}${node 3 false}${node 4 true}
      ${cut 1 3}${cut 1 4}${cut 2 4}
      [[traffic]]
      kind = "bulk"
      name = "bulk"
      from = 1
      to = 4
      start_s = 90
      duration_s = 60

      [[assert]]
      name = "carries"
      metric = "throughput_mbps"
      flow = "bulk"
      start_s = 100
      duration_s = 45
      thresholds = ["med > 0"]
    '';
  variants = {
    dual = "ground";
    mesh24 = "uas";
  };
  # The runs, a seed at a time, each variant in turn, so any drift of simhost over the runs falls
  # on both.
  runs = lib.concatMap (
    seed:
    lib.mapAttrsToList (variant: mounting: {
      inherit variant seed;
      scenario = "${scenario variant mounting seed}";
    }) variants
  ) seeds;
  # Each variant by its scenario of the first seed: a run is put in its variant by its scenario's
  # name, the same for every seed.
  comparison = pkgs.writeText "band-gain.toml" ''
    name = "band-gain"

    [variants]
    ${lib.concatStrings (
      lib.mapAttrsToList (variant: mounting: ''
        ${variant} = { scenario = "${scenario variant mounting (lib.head seeds)}" }
      '') variants
    )}
    [[compare]]
    name = "dual-band-gain"
    metric = "throughput_mbps"
    flow = "bulk"
    start_s = 100
    duration_s = 45
    aggregation = "med"
    variant = "dual"
    baselines = ["mesh24"]
    thresholds = ["ratio >= 1.5"]
  '';
in
pkgs.testers.runNixOSTest {
  name = "sim-band-gain";
  imports = [ ./defaults.nix ];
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
    # Four node containers, one more than simhost-size.nix's VM holds, and room for the flow.
    virtualisation = {
      cores = lib.mkForce 4;
      memorySize = lib.mkForce 3072;
    };
  };

  testScript = import ./script.nix ./sim-band-gain.py {
    inherit runs;
    comparison = "${comparison}";
  };
}
