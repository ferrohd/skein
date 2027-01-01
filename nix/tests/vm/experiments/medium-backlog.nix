# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiment `medium-backlog` (#408, #457): does a dead link back up wmediumd's medium by seconds,
# and does a lossy one stall the frames after a lost one? Four runs on one simhost, each with a link
# cut, or degraded, from 75 s to 85 s under a probe of 50 datagrams a second:
# - `a`: sim-traffic's nodes 1 and 4 on both bands, the cut on both;
# - `b`: the same on mesh24 alone, so nothing escapes to another medium;
# - `c`: nodes 1, 4 and 7 in mutual range on mesh24 alone, the cut of 1–7 alone, probes 1→7
#   (`cut`), 1→4 (`same-sender`: node 1's frames to node 4, on an untouched link) and 4→7
#   (`other-sender`: another node's, on an untouched link of the same channel);
# - `d`: b's nodes, the link 1–4 degraded instead of cut, to where some frames are given up.
# Each run's directory, hwsim's counters of each radio before the cut and at the end, and the
# journals of wmediumd and skein-sim go into $out/<run>/, with a summary the script works out from
# them. Script: medium-backlog.py. Not in `nix flake check` (about 8 min): an experiment,
# `experiments.medium-backlog`, run by its driver, which keeps $out whatever the result
# (nix/flake/experiments.nix).
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  node = id: x: y: ''
    [[nodes]]
    id = ${toString id}
    trajectory = { kind = "static", pos = [${x}, ${y}], height_m = 1.5 }
    eud = { attached = true }
  '';
  probe = name: from: to: ''
    [[traffic]]
    kind = "probe"
    name = "${name}"
    from = ${toString from}
    to = ${toString to}
    start_s = 40
    duration_s = 60
  '';
  cut = a: b: ''
    [[events]]
    at_s = 75
    kind = "link_cut"
    nodes = [${toString a}, ${toString b}]

    [[events]]
    at_s = 85
    kind = "link_restore"
    nodes = [${toString a}, ${toString b}]
  '';
  # Run d's link 1–4 lowered from 23 dB (below) to where frames are given up after all their tries
  # while the link holds. From a sweep on main before #457, 2026-12-26: 15–21 dB lose everything
  # for 3–5 s until rate control settles, then nothing; 22 dB (1 dB left; wmediumd's SNRs are whole
  # dB) gives up about 45 frames of the probe's 50 a second until the restore.
  lossyDb = 22;
  degrade = a: b: ''
    [[events]]
    at_s = 75
    kind = "link_degrade"
    nodes = [${toString a}, ${toString b}]
    band = "mesh24"
    attenuation_db = ${toString lossyDb}

    [[events]]
    at_s = 85
    kind = "link_restore"
    nodes = [${toString a}, ${toString b}]
    band = "mesh24"
  '';
  # As sim-traffic: the flows start at 40 s, once bridge loop avoidance lets ARP through (#164);
  # mesh5 joins after its 60-s CAC. `uas` nodes run mesh24 alone (05 §2), at a ground node's limit
  # (05 §3.2), and a scenario cannot turn a band off otherwise.
  scenario =
    name: mounting: body:
    pkgs.writeText "medium-backlog-${name}.toml" ''
      name = "medium-backlog-${name}"
      duration_s = 110
      seed = 1

      [settings]
      node.profile = "etsi"
      node.mounting = "${mounting}"
      mesh.name = "a"

      ${body}
    '';
  # A probe's name and ends, for the script.
  ends = name: from: to: { inherit name from to; };
  # Seed 1 (`skein-sim check --links`): 1–4 at 23 dB on mesh24 (19 dB on mesh5) 100 m apart; in
  # the 100-m triangle of c, 1–7 at 18 dB and 4–7 at 27 dB.
  runs = [
    {
      name = "a";
      scenario = "${scenario "a" "ground" (
        node 1 "0.0" "0.0" + node 4 "100.0" "0.0" + probe "reroute" 1 4 + cut 1 4
      )}";
      nodes = [
        1
        4
      ];
      probes = [ (ends "reroute" 1 4) ];
    }
    {
      name = "b";
      scenario = "${scenario "b" "uas" (
        node 1 "0.0" "0.0" + node 4 "100.0" "0.0" + probe "reroute" 1 4 + cut 1 4
      )}";
      nodes = [
        1
        4
      ];
      probes = [ (ends "reroute" 1 4) ];
    }
    {
      name = "c";
      scenario = "${scenario "c" "uas" (
        node 1 "0.0" "0.0"
        + node 4 "100.0" "0.0"
        + node 7 "50.0" "86.6"
        + probe "cut" 1 7
        + probe "same-sender" 1 4
        + probe "other-sender" 4 7
        + cut 1 7
      )}";
      nodes = [
        1
        4
        7
      ];
      probes = [
        (ends "cut" 1 7)
        (ends "same-sender" 1 4)
        (ends "other-sender" 4 7)
      ];
    }
    {
      name = "d";
      scenario = "${scenario "d" "uas" (
        node 1 "0.0" "0.0" + node 4 "100.0" "0.0" + probe "lossy" 1 4 + degrade 1 4
      )}";
      nodes = [
        1
        4
      ];
      probes = [ (ends "lossy" 1 4) ];
    }
  ];
in
pkgs.testers.runNixOSTest {
  name = "medium-backlog";
  imports = [ ../lib/defaults.nix ];
  nodes.machine = {
    imports = [
      simhostModule
      ../lib/simhost-size.nix
    ];
    skein.simhost = {
      enable = true;
      package = skeinSim;
      inherit nodeSystem;
    };
    # hwsim's counters of each radio (d_tx_dropped).
    environment.systemPackages = [ pkgs.ethtool ];
  };

  testScript = import ../lib/script.nix ./medium-backlog.py {
    inherit runs;
    guest_files = "${../lib/guest_files.py}";
  };
}
