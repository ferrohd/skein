# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-events` (S2.09a, S2.14f; 08 §2.4, §4, ADR-107, ADR-204): skein-sim plays a scenario's
# events on the testbed, each at its time from the run's t = 0, and logs each: a link degraded, a
# jammer near one receiver, an EUD unplugged and plugged in again, the uplink placeholders, a link
# cut and restored, radar on a node's mesh5, which stays on that node (ADR-109), and a link turned
# gray and restored. Script: sim-events.py.
{
  pkgs,
  scenarioLib,
  simTest,
  nodeSystem,
}:
let
  inherit (scenarioLib) event;
  # Node 1, a gateway with an EUD, and node 4 with one, 100 m away: both bands well above their
  # peering thresholds (seed 1, `skein-sim check --links`). mesh5 joins after its 60-s CAC, at about
  # t = 55 s.
  scenario = scenarioLib.file "sim-events" {
    name = "sim-events";
    duration_s = 3600;
    seed = 1;
    inherit (scenarioLib) settings;
    nodes = [
      (scenarioLib.withEud 1 0.0 0.0 // { settings.gateway.uplink_enabled = true; })
      (scenarioLib.withEud 4 100.0 0.0)
    ];
    # Node 4's EUD broadcasts through the gray link and around it, long after bridge loop
    # avoidance's hold of about 30 s (#164).
    traffic = [
      {
        kind = "broadcast";
        name = "gray-broadcast";
        from = [ 4 ];
        every_s = 1;
        size_b = 64;
        start_s = 115;
        duration_s = 45;
      }
    ];
    events = [
      (event 20 "link_degrade" {
        nodes = [
          1
          4
        ];
        band = "mesh24";
        attenuation_db = 10;
      })
      (event 30 "link_restore" {
        nodes = [
          1
          4
        ];
        band = "mesh24";
      })
      (event 30 "jam_band" {
        node = 1;
        band = "mesh24";
        interference_dbm = -81;
        duration_s = 15;
      })
      (event 50 "eud_detach" { node = 1; })
      (event 60 "eud_attach" { node = 1; })
      (event 65 "uplink_unreachable" { node = 1; })
      (event 66 "uplink_down" { node = 1; })
      (event 67 "uplink_up" { node = 1; })
      (event 75 "link_cut" {
        nodes = [
          4
          1
        ];
      })
      (event 90 "link_restore" {
        nodes = [
          1
          4
        ];
      })
      (event 105 "radar" { node = 4; })
      (event 125 "link_gray" {
        nodes = [
          1
          4
        ];
      })
      (event 150 "link_restore" {
        nodes = [
          4
          1
        ];
      })
    ];
    # Judged when the test stops the run (ADR-127, ADR-134). The radar moves node 4's mesh5 within
    # EN 301 893's Channel Move Time, 10 s (T24); both nodes are on the pair's 5660 MHz from the
    # end of the CAC to the radar; each node has one peer. The last is built to fail: node 4 is
    # never on 5660 MHz again in the test's time.
    "assert" = [
      {
        name = "radar-moves";
        metric = "channel_move_s";
        node = 4;
        thresholds = [
          "max <= 10"
          "count == 1"
        ];
      }
      {
        name = "pair-before-radar";
        metric = "channel_mhz";
        band = "mesh5";
        start_s = 60;
        duration_s = 45;
        thresholds = [
          "min == 5660"
          "max == 5660"
        ];
      }
      {
        name = "mesh5-on";
        metric = "on_channel";
        band = "mesh5";
        start_s = 60;
        duration_s = 45;
        thresholds = [ "rate == 1" ];
      }
      {
        name = "one-peer";
        metric = "peers";
        band = "mesh24";
        start_s = 10;
        thresholds = [ "max == 1" ];
      }
      {
        name = "still-on-5660";
        metric = "channel_mhz";
        node = 4;
        band = "mesh5";
        start_s = 107;
        thresholds = [ "min == 5660" ];
      }
    ];
  };
in
pkgs.testers.runNixOSTest {
  name = "sim-events";
  imports = [ (simTest nodeSystem) ];

  testScript = import ./lib/script.nix ./sim-events.py {
    scenario = "${scenario}";
    nodeConfig = "${nodeSystem}/etc/skein";
    guest_files = "${./lib/guest_files.py}";
    journal = "${./lib/journal.py}";
  };
}
