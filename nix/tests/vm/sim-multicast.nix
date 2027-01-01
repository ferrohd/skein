# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-multicast` (S2.10b, S2.27, S2.25; 08 §2.4, ADR-121, ADR-140, ADR-171): skein-sim runs
# a scenario's multicast flows, SA and chat between the EUDs of three nodes in a line and PTT
# between the nodes, and broadcasts between the EUDs, and writes what each measured into the run's
# directory; captures show what went on the wire, the airtime what went on the air. After them, node
# 1's datagrams to a talkgroup show batman-adv's multicast envelope across node 4. Script:
# sim-multicast.py.
{
  pkgs,
  scenarioLib,
  simTest,
  nodeSystem,
}:
let
  # Nodes 1, 4 and 7, 150 m apart in a line (seed 1, `skein-sim check --links`): 1–4 and 4–7 above
  # both bands' peering thresholds, 1–7 below them (−87 dBm on mesh24, −95 dBm on mesh5, against
  # −80 and −82, 04 §4.1), so what goes between 1 and 7 crosses node 4. Node 7's EUD never sends
  # IGMP (08 §2.1, T22). The flows start at 40 s, once the EUDs reach each other: bridge loop
  # avoidance holds back broadcasts for about 30 s after bat0 starts (#164). Their periods are
  # short, for a short test. The broadcasts (ADR-140), appended so the other flows keep their names
  # and draws, run from 70 s to 85 s: both bands are up (mesh5's links come up at 65–66 s, after
  # its 60-s CAC; runs of 2026-12-27) and the receivers' IGMP reports, which batman-adv floods when
  # the windows open at 40 s, are over, so the window's floods are the broadcasts'. The probe from
  # EUD 1 to EUD 7, appended too, runs while the script sends node 1's datagrams to talkgroup 2
  # after the broadcasts: the bands node 4 relays its packets on, beside those of the multicast
  # packets (S2.25, #435).
  scenario = scenarioLib.file "sim-multicast" {
    name = "sim-multicast";
    duration_s = 3600;
    seed = 1;
    inherit (scenarioLib) settings;
    nodes = [
      (scenarioLib.withEud 1 0.0 0.0)
      (scenarioLib.withEud 4 150.0 0.0)
      (
        scenarioLib.static 7 300.0 0.0
        // {
          eud = {
            attached = true;
            igmp = false;
          };
        }
      )
    ];
    traffic = [
      {
        kind = "cot";
        from = [
          1
          7
        ];
        every_s = 2;
        size_b = 578;
        start_s = 40;
        duration_s = 40;
      }
      {
        kind = "geochat";
        from = [ 4 ];
        every_s = 5;
        size_b = 141;
        start_s = 40;
        duration_s = 40;
      }
      {
        kind = "ptt";
        talkgroup = 1;
        talkers = [
          1
          7
        ];
        burst_s = 2;
        every_s = 5;
        start_s = 40;
        duration_s = 40;
      }
      {
        kind = "broadcast";
        from = [
          1
          4
          7
        ];
        every_s = 1;
        size_b = 64;
        start_s = 70;
        duration_s = 15;
      }
      {
        kind = "probe";
        from = 1;
        to = 7;
        start_s = 90;
        duration_s = 90;
      }
    ];
    # Judged when the test stops the run (ADR-127 item 6): every EUD gets every other EUD's
    # broadcasts (ADR-140 item 6).
    "assert" = [
      {
        name = "broadcast-delivered";
        metric = "delivered";
        flow = "broadcast-4";
        thresholds = [ "rate == 1" ];
      }
    ];
  };
in
pkgs.testers.runNixOSTest {
  name = "sim-multicast";
  imports = [ (simTest nodeSystem) ];
  nodes.machine = {
    environment.systemPackages = [
      pkgs.ethtool
      pkgs.tcpdump
    ];
  };

  testScript = import ./lib/script.nix ./sim-multicast.py {
    scenario = "${scenario}";
    guest_files = "${./lib/guest_files.py}";
    journal = "${./lib/journal.py}";
  };
}
