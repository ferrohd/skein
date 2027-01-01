# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiment `sim-bcast-restart` (#420, S2.28): which of a rebooted node's batman-adv broadcasts its
# neighbours drop, and why: batman's broadcast window of 64 numbers and its 30-s reset protection,
# and bridge loop avoidance's hold after bat0 starts. Nodes 1, 4 and 7 stand in line, mesh24 alone
# (`uas`: no CAC, one window per bat0); node 7 reboots and sends probes in each run's phases, and
# node 4's mesh24 and the bat0 of nodes 4 and 1 are captured. The runs, each a skein-sim run of its
# own, so each starts from fresh originator tables:
# - `quiet`: BLA off, a few probes, then a reboot: case A, the new numbers the old instance used
#   are dropped until the count passes them;
# - `busy`: BLA off, more probes than the window holds, then a reboot: the first new number resets
#   the window;
# - `double`: BLA off, a reboot after many probes, then another within the 30-s protection that
#   the first one's reset armed: case B, every new number dropped until it ends;
# - `bla`: BLA as the node sets it, three reboots, broadcast and multicast probes after each: how
#   long the hold keeps node 7's broadcasts in;
# - `quiet-stock`: `quiet` with BLA as the node sets it: case A after the hold;
# - `eud`: as `quiet-stock`, with node 7's EUD sending a quiet `broadcast` flow (ADR-140) to node
#   1's EUD across the reboot.
# Script: sim-bcast-restart.py. Not in `nix flake check` (about 25 min): an experiment,
# `experiments.sim-bcast-restart`, run by its driver, which keeps $out whatever the result
# (nix/flake/experiments.nix).
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
  # The runs to make, by name; all of them by default.
  only ? null,
}:
let
  inherit (pkgs) lib;
  # Probes from node 7's namespace: `ping -b` to the mesh subnet's broadcast address (04 §9), or a
  # ping to 224.0.0.1 out of br0; `count` of them, `interval` s apart, from `start` s of the run.
  bcast = start: count: interval: {
    kind = "bcast";
    inherit start count interval;
  };
  mcast = start: count: interval: {
    kind = "mcast";
    inherit start count interval;
  };
  # Counts on either side of the window, BATADV_TQ_LOCAL_WINDOW_SIZE (64, main.h): a quiet node's
  # few, and more than the window holds. Each after-reboot phase sends past the old instance's last
  # number, so the end of case A shows.
  runs = [
    {
      name = "quiet";
      bla = "off";
      reboots = [ 60 ];
      phases = [
        (bcast 40 20 0.5)
        (bcast 75 70 0.5)
      ];
      eud = false;
      duration = 125;
    }
    {
      name = "busy";
      bla = "off";
      reboots = [ 60 ];
      phases = [
        (bcast 30 120 0.2)
        (bcast 75 40 0.5)
      ];
      eud = false;
      duration = 110;
    }
    {
      # The burst after the first reboot sets node 4's last number past the window; the second
      # reboot comes within the 30 s of protection the first one's reset armed (BATADV_RESET_PROTECTION_MS).
      name = "double";
      bla = "off";
      reboots = [
        60
        88
      ];
      phases = [
        (bcast 30 120 0.2)
        (bcast 77 120 0.05)
        (bcast 98 80 0.5)
      ];
      eud = false;
      duration = 145;
    }
    {
      name = "bla";
      bla = "stock";
      reboots = [
        60
        150
        240
      ];
      phases = [
        (bcast 40 10 0.5)
        (bcast 61 90 0.5)
        (mcast 61 45 1)
        (bcast 151 90 0.5)
        (mcast 151 45 1)
        (bcast 241 90 0.5)
        (mcast 241 45 1)
      ];
      eud = false;
      duration = 300;
    }
    {
      name = "quiet-stock";
      bla = "stock";
      reboots = [ 60 ];
      phases = [
        (bcast 40 20 0.5)
        (bcast 70 120 0.5)
      ];
      eud = false;
      duration = 145;
    }
    {
      name = "eud";
      bla = "stock";
      reboots = [ 100 ];
      phases = [ ];
      eud = true;
      duration = 200;
    }
  ];
  node = id: x: eud: ''
    [[nodes]]
    id = ${toString id}
    trajectory = { kind = "static", pos = [${x}, 0.0], height_m = 1.5 }
    ${lib.optionalString eud "eud = { attached = true }"}
  '';
  reboot = at: ''
    [[events]]
    at_s = ${toString at}
    kind = "reboot"
    node = 7
  '';
  # The EUD run's flow: a datagram every 5 s from node 7's EUD, a quiet node's (#421), received by
  # node 1's EUD two hops away.
  flow = ''
    [[traffic]]
    kind = "broadcast"
    name = "bcast-quiet"
    from = [7]
    every_s = 5
    size_b = 64
    start_s = 40
  '';
  # 150 m apart: neighbours at -74 and -70 dBm, nodes 1 and 7 at -87 dBm (SNR 4 dB), below mesh24's
  # mesh_rssi_threshold (04 §4.1), so node 1 hears node 7 through node 4 alone (seed 1, `skein-sim
  # check --links`, 2026-12-30).
  scenario =
    run:
    pkgs.writeText "sim-bcast-restart-${run.name}.toml" ''
      name = "sim-bcast-restart-${run.name}"
      duration_s = ${toString run.duration}
      seed = 1

      [settings]
      node.profile = "etsi"
      node.mounting = "uas"
      mesh.name = "a"

      ${node 1 "0.0" run.eud}
      ${node 4 "150.0" false}
      ${node 7 "300.0" run.eud}
      ${lib.concatMapStrings reboot run.reboots}
      ${lib.optionalString run.eud flow}
    '';
in
pkgs.testers.runNixOSTest {
  name = "sim-bcast-restart";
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
    environment.systemPackages = [ pkgs.tcpdump ];
  };

  testScript = import ../lib/script.nix ./sim-bcast-restart.py {
    runs = map (run: run // { scenario = "${scenario run}"; }) (
      if only == null then runs else builtins.filter (run: builtins.elem run.name only) runs
    );
    guest_files = "${../lib/guest_files.py}";
  };
}
