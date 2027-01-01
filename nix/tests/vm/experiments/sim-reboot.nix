# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-reboot` (#278): node 4 of three nodes in line goes off and comes back, a cycle at a
# time, and both its neighbours peer with its new instance again on each band. The cycles:
# - `reboot`: a clean shutdown, whose CLOSE frames both neighbours get, then a new instance;
# - `crash`: off at once and on again within a few seconds, so neither neighbour gets a CLOSE and
#   both still hold the old instance's peering when the new one comes;
# - `lost-close`: a reboot while link 4–7 is cut, so node 7 alone misses the CLOSE;
# - `stalled-crash`: a crash, with node 4's new supplicants stalled in turn through their new
#   peerings, so they answer later than SAE's retransmission period;
# - `fast-retransmission`: no power event; node 4 joins each band again with SAE's retransmission
#   period at 1 ms, so it sends its Confirm again before its neighbour's reaches it, as a node under
#   load does a second later. A cycle after it shows what its neighbours kept of that peering.
# Script: sim-reboot.py. Not in `nix flake check` (#278: about 80 s plus 160 s a cycle): an
# experiment, `experiments.sim-reboot`, with the debug log on and run by its driver, which keeps
# $out whatever the result (nix/flake/experiments.nix).
{
  pkgs,
  lib,
  scenarioLib,
  simTest,
  simNode,
  # The static mesh's debug log, wpa_supplicant's messages included (#278).
  debug ? true,
  cycles ? [
    "reboot"
    "crash"
    "lost-close"
  ],
  # false: record each cycle's outcome and the nodes' journals in $out without failing. An experiment
  # until #278's fix, when it becomes a check (true).
  check ? false,
}:
let
  nodeSystem =
    (simNode.extendModules {
      modules = [ { skein.staticMesh.debug = debug; } ];
    }).config.system.build.toplevel;
  inherit (scenarioLib) event;
  # mesh5 joins after its 60-s CAC, at about t = 60 s; a cycle takes at most about 140 s: a reboot
  # (7 s in sim-power, CI run 51568351648, 2026-12-24), the CAC of the new radio, the peerings.
  first = 100;
  every = 160;
  at = i: first + i * every;
  pair = a: b: {
    nodes = [
      a
      b
    ];
  };
  cycle =
    i: kind:
    if kind == "reboot" then
      [ (event (at i) "reboot" { node = 4; }) ]
    else if kind == "crash" || kind == "stalled-crash" then
      [
        (event (at i) "crash" { node = 4; })
        (event (at i + 1) "node_up" { node = 4; })
      ]
    else if kind == "lost-close" then
      # Node 7 last hears node 4 1 s before the reboot and again 10 s after it, well within
      # mesh_max_inactivity (30 s, 04 §4.1), so it keeps the old peering.
      [
        (event (at i - 1) "link_cut" (pair 4 7))
        (event (at i) "reboot" { node = 4; })
        (event (at i + 10) "link_restore" (pair 4 7))
      ]
    else if kind == "fast-retransmission" then
      # The script's: node 4 joins again, with no power event.
      [ ]
    else
      throw "sim-reboot: unknown cycle ${kind}";
  # Nodes 1 (with an EUD), 4 and 7, 100 m apart in line, as in sim-power: each hears its
  # neighbours on both bands (seed 1, `skein-sim check --links`).
  events = lib.concatLists (lib.imap0 cycle cycles);
  scenario = scenarioLib.file "sim-reboot" (
    {
      name = "sim-reboot";
      duration_s = 3600;
      seed = 1;
      inherit (scenarioLib) settings;
      nodes = [
        (scenarioLib.withEud 1 0.0 0.0)
        (scenarioLib.static 4 100.0 0.0)
        (scenarioLib.static 7 200.0 0.0)
      ];
    }
    // lib.optionalAttrs (events != [ ]) { inherit events; }
  );
in
pkgs.testers.runNixOSTest {
  name = "sim-reboot";
  imports = [ (simTest nodeSystem) ];

  testScript = import ../lib/script.nix ./sim-reboot.py {
    scenario = "${scenario}";
    inherit cycles check;
    cycle_starts = map at (lib.range 0 (builtins.length cycles - 1));
    node_state = "${../lib/node_state.py}";
    guest_files = "${../lib/guest_files.py}";
  };
}
