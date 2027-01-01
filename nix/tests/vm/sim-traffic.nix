# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-traffic` (S2.10a, S2.13a, S2.13b; 08 §2.4, §2.6, §4, ADR-110, ADR-127, ADR-135):
# skein-sim runs a scenario's flows between the EUDs of two nodes, a probe, TCP bulk and UDP bulk,
# and writes what each measured into the run's directory; a cut of their link shows as a gap in the
# probe's arrivals; nothing is lost before the medium (ADR-129), and the mesh knows each EUD before
# the flows (ADR-132). When the run ends, its asserts are judged, one of them built to fail, into
# its report with plots and what the run ran on; the datagrams sent once the link is back go out
# at once (ADR-136), and hwsim frees no frame waiting for its tx status (ADR-139). Script:
# sim-traffic.py.
{
  pkgs,
  scenarioLib,
  simTest,
  nodeSystem,
}:
let
  inherit (scenarioLib) event;
  # Nodes 1 and 4, 100 m apart, each with an EUD: both bands well above their peering thresholds
  # (seed 1, `skein-sim check --links`). The flows start at 40 s, once the EUDs reach each other:
  # bridge loop avoidance holds back broadcasts, ARP included, for about 30 s after bat0 starts
  # (#164). The run ends by itself at 110 s, after the probe's window.
  scenarioWith = asserts: {
    name = "sim-traffic";
    duration_s = 110;
    seed = 1;
    inherit (scenarioLib) settings;
    nodes = [
      (scenarioLib.withEud 1 0.0 0.0)
      (scenarioLib.withEud 4 100.0 0.0)
    ];
    traffic = [
      {
        kind = "probe";
        name = "reroute";
        from = 1;
        to = 4;
        start_s = 40;
        duration_s = 60;
      }
      {
        kind = "bulk";
        name = "download";
        from = 4;
        to = 1;
        start_s = 40;
        duration_s = 30;
      }
      {
        kind = "bulk";
        name = "upload";
        from = 1;
        to = 4;
        protocol = "udp";
        rate_mbps = 2;
        size_b = 1200;
        start_s = 40;
        duration_s = 20;
      }
      {
        kind = "video_source";
        node = 4;
      }
    ];
    events = [
      (event 75 "link_cut" {
        nodes = [
          1
          4
        ];
      })
      (event 85 "link_restore" {
        nodes = [
          1
          4
        ];
      })
    ];
    "assert" = asserts;
  };
  # Each holds with room in this run but `no-gap`, which the cut breaks: a gap of at least 10 s.
  # The bounds are loose: the download fills the link from 40 s to 70 s, which delays the probe's
  # datagrams and the upload's. Runs on 2026-12-24 lost none before the cut once nothing was lost
  # before the medium (ADR-129) nor to the EUDs' first ARP (ADR-132), with a p(95) delay of 20 ms;
  # before, 96.9 % and 96 ms. The bounds are re-derived from CI's runs (#381).
  holding = [
    {
      name = "probe-delivered";
      metric = "delivered";
      flow = "reroute";
      start_s = 40;
      duration_s = 35;
      thresholds = [ "rate >= 0.9" ];
    }
    # The whole probe: the datagrams queued during the cut wait in mac80211's queues, which hwsim
    # takes frames from as they complete, and are dropped there instead of arriving late (ADR-139).
    {
      name = "probe-delay";
      metric = "delay_s";
      flow = "reroute";
      thresholds = [
        "med < 0.1"
        "p(95) < 1"
        "count >= 2000"
      ];
    }
    {
      name = "cut-heals";
      metric = "reroute_s";
      flow = "reroute";
      event = "link_cut";
      thresholds = [
        "max < 30"
        "count == 1"
      ];
    }
    {
      name = "download-carries";
      metric = "throughput_mbps";
      flow = "download";
      thresholds = [
        "count >= 25"
        "med > 0"
      ];
    }
    {
      name = "upload-delivered";
      metric = "delivered";
      flow = "upload";
      thresholds = [ "rate >= 0.5" ];
    }
    {
      name = "control-airtime";
      metric = "control_pct";
      thresholds = [
        "count >= 100"
        "max < 50"
      ];
    }
    # The datagrams sent once the link is back go out at once: no backlog of the cut holds them
    # (#408, ADR-136). Runs on 2026-12-25 with patch 0008: 31 and 35 ms here, at most 44 ms in the
    # experiment medium-backlog; before it, 13 s.
    {
      name = "restore-drains";
      metric = "delay_s";
      flow = "reroute";
      start_s = 85;
      thresholds = [ "max < 0.5" ];
    }
  ];
  failing = [
    {
      name = "no-gap";
      metric = "gap_s";
      flow = "reroute";
      thresholds = [ "max < 1" ];
    }
  ];
  scenario = scenarioLib.file "sim-traffic" (scenarioWith (holding ++ failing));
  # The same run without the assert built to fail, for `skein-sim assess --scenario`.
  holdingOnly = scenarioLib.file "sim-traffic-holding" (scenarioWith holding);
in
pkgs.testers.runNixOSTest {
  name = "sim-traffic";
  imports = [ (simTest nodeSystem) ];
  nodes.machine = {
    # hwsim's counters of each radio (d_tx_failed).
    environment.systemPackages = [ pkgs.ethtool ];
  };

  testScript = import ./lib/script.nix ./sim-traffic.py {
    scenario = "${scenario}";
    holding = "${holdingOnly}";
    guest_files = "${./lib/guest_files.py}";
    beacons = "${./lib/beacons.py}";
  };
}
