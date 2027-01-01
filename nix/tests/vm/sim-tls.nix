# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-tls` (S2.10c; 08 §2.4, §4, T25, ADR-126): skein-sim runs TLS sessions between the
# EUDs of nodes 1 and 7, two hops apart, both ways, and writes a row per session; batman's counters
# and captures at the EUDs show what crossed the mesh. Script: sim-tls.py.
{
  pkgs,
  scenarioLib,
  simTest,
  nodeSystem,
}:
let
  # Nodes 1, 4 and 7, 150 m apart in a line, as in sim-multicast (seed 1): 1–7 below both bands'
  # peering thresholds, so the sessions cross node 4. They start at 45 s, once the mesh has formed
  # and bridge loop avoidance lets ARP through (#164). 64 KiB: RFC 9411's largest HTTPS object for
  # transaction latency (ADR-126).
  sessions = from: to: {
    kind = "tcp_tls";
    inherit from to;
    every_s = 5;
    size_b = 65536;
    start_s = 45;
    duration_s = 40;
  };
  scenario = scenarioLib.file "sim-tls" {
    name = "sim-tls";
    duration_s = 3600;
    seed = 1;
    inherit (scenarioLib) settings;
    nodes = [
      (scenarioLib.withEud 1 0.0 0.0)
      (scenarioLib.withEud 4 150.0 0.0)
      (scenarioLib.withEud 7 300.0 0.0)
    ];
    traffic = [
      (sessions 1 7)
      (sessions 7 1)
    ];
    # T25, judged when the test stops the run (ADR-127, ADR-134): every session completes, and
    # batman-adv sends no fragment on the air.
    "assert" = [
      {
        name = "sessions-there";
        metric = "completed";
        flow = "tcp-tls-1";
        thresholds = [
          "rate == 1"
          "count == 8"
        ];
      }
      {
        name = "sessions-back";
        metric = "completed";
        flow = "tcp-tls-2";
        thresholds = [
          "rate == 1"
          "count == 8"
        ];
      }
      {
        name = "unfragmented";
        metric = "frames";
        category = "fragment";
        thresholds = [ "max == 0" ];
      }
    ];
  };
in
pkgs.testers.runNixOSTest {
  name = "sim-tls";
  imports = [ (simTest nodeSystem) ];
  nodes.machine = {
    environment.systemPackages = [
      pkgs.ethtool
      pkgs.tcpdump
    ];
  };

  testScript = import ./lib/script.nix ./sim-tls.py {
    scenario = "${scenario}";
    guest_files = "${./lib/guest_files.py}";
    journal = "${./lib/journal.py}";
  };
}
