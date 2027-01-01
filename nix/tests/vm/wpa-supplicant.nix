# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `wpa-supplicant` (S1.10, ADR-084): Skein's wpa_supplicant forms the meshes of 04 §4 on
# mac80211_hwsim radios (channels=1, as DFS needs). Node A uses the radios in the root namespace,
# node B the ones moved into the namespace `b`, so traffic crosses the simulated air.
# - mesh5: SAE mesh on the DFS pair 100+104 after the 60-s CAC (patch 010);
# - mesh24: HE40 on channels 1+5 with noscan=1 despite a 2.4-GHz network inside the 40-MHz channel,
#   where the 20/40 coexistence rules would fall back to 20 MHz (backport 005 + patches 300/301);
# - mcast_rate=24 passed at mesh join and used on the air (patches 460/463);
# - fixed_freq=1 keeps the primary channel despite an access point on the secondary (patch 464);
# - a radar on A's mesh5 stays in A's namespace: Skein's cfg80211 (ADR-109) marks the channel
#   unavailable on A's other radio, not on B's, and B does not detect it;
# - PMF: Skein's cfg80211 accepts the mesh IGTKs (ADR-131), so no key is refused, each node holds
#   its own IGTK and its peer's, and B verifies the channel switch announcement A broadcasts when
#   it moves its mesh24 by A's IGTK;
# - a socket released in B's namespace with the port IDs of A's mesh24 supplicant leaves A's mesh as
#   it was: Skein's cfg80211 acts on a released socket only in its own namespace (ADR-160).
# - the skein module's wpa_supplicant@ units, started and stopped over D-Bus through skein-systemd as
#   skein-radiod will run them (ADR-186): their commands timed, the measurement of radiod's command
#   bound (ADR-192 item 2, ADR-228); the control sockets' directory kept when one band stops
#   (ADR-209); a stop systemd kills, read on the next stop with the shipped timeouts, and by the
#   pinned stop itself with the job timeout lifted.
# The radar move (011/012/013) is exercised by the dfs-radar scenario (S3.06).
# Script: wpa-supplicant.py.
{
  pkgs,
  skeinModule,
  skeinPkgs,
  wpaSupplicant,
}:
let
  # skein-systemd's example that times a unit's start or stop as radiod runs it (ADR-192, ADR-228).
  unitJob = skeinPkgs.rust.examples.unit-job;
  meshConfig = import ./lib/mesh-config.nix { inherit pkgs; };
  mesh5 = meshConfig {
    frequency = 5500;
    rssi = -82;
  };
  # Starts disabled, so both nodes scan and see the 2.4-GHz access point first.
  mesh24 = meshConfig {
    frequency = 2412;
    rssi = -80;
    extra = [
      "noscan=1"
      "disabled=1"
    ];
  };
  # The wpa_supplicant@ units' meshes, 04 §4.1's settings with a mesh of their own, so their peers in
  # the namespace `c` never peer with nodes A and B. mesh5 on 108+112, an etsi pair other than A's
  # and B's, so its CACs leave 100+104 as A's and B's CAC finds it.
  unitMesh24 = meshConfig {
    frequency = 2412;
    rssi = -80;
    extra = [ "noscan=1" ];
    ssid = "skein-units";
  };
  unitMesh5 = meshConfig {
    frequency = 5540;
    rssi = -82;
    ssid = "skein-units";
  };
  # Runtime drop-ins the test installs and removes on wpa_supplicant@mesh24 (systemd.unit(5)):
  # - slowStop: a stop slower than the units' TimeoutStopSec, so systemd kills it; the unit's own
  #   timeouts stay, as shipped;
  # - noJobTimeout: no job timeout, so the killing stop's job ends after the kill, and the client,
  #   with a longer bound (--within), reads its result;
  # - collectFailed: a failed unit unloaded at once, so only a pinned stop still reads its result.
  slowStop = pkgs.writeText "slow-stop.conf" ''
    [Service]
    ExecStop=${pkgs.coreutils}/bin/sleep 1
  '';
  noJobTimeout = pkgs.writeText "no-job-timeout.conf" ''
    [Unit]
    JobTimeoutSec=infinity
  '';
  collectFailed = pkgs.writeText "collect-failed.conf" ''
    [Unit]
    CollectMode=inactive-or-failed
  '';
  # A mesh on 36+40 that starts disabled, so a scan can see the access point first.
  obssMesh = pkgs.writeText "mesh-obss.conf" ''
    ctrl_interface=/run/wpa_supplicant
    country=IT
    user_mpm=1
    network={
        ssid="skein-obss"
        mode=5
        frequency=5180
        fixed_freq=1
        ht40=1
        max_oper_chwidth=0
        key_mgmt=SAE
        sae_password="correct horse battery"
        ieee80211w=2
        disabled=1
    }
  '';
  # A 2.4-GHz access point on channel 3, inside the 40-MHz channel 1+5 (20/40 coexistence).
  neighbourAp = pkgs.writeText "ap-24.conf" ''
    interface=wlan6
    driver=nl80211
    ssid=neighbour
    country_code=IT
    hw_mode=g
    channel=3
    ieee80211n=1
  '';
  # An access point whose primary channel is the mesh's secondary (40, with 36 below it).
  obssAp = pkgs.writeText "ap-obss.conf" ''
    interface=wlan5
    driver=nl80211
    ssid=obss
    country_code=IT
    hw_mode=a
    channel=40
    ieee80211n=1
    ht_capab=[HT40-]
  '';
in
pkgs.testers.runNixOSTest {
  name = "wpa-supplicant";
  imports = [ ./lib/defaults.nix ];
  nodes.machine = {
    imports = [ skeinModule ];
    # The skein module with its defaults, as the reference node has it (nix/tests/reference-node.nix):
    # no platform module, so no static mesh. Its wpa_supplicant@ units are the ones skein-radiod runs.
    disabledModules = [ { key = "skein/platforms"; } ];
    skein = {
      enable = true;
      platform = "sim";
      kernel.enable = true;
      # No bat0 here.
      batman.enable = false;
      wpaSupplicant.package = wpaSupplicant;
    };
    # The test starts each unit 40 times and more, about every 5 s; systemd's default start limit (5
    # starts in 10 s) would refuse a start, which radiod answers with a reset-failed first (S3.04).
    # On this test's node only.
    systemd.services."wpa_supplicant@".startLimitIntervalSec = 0;
    # The stock signed wireless-regdb (05 §5.1).
    hardware.wirelessRegulatoryDatabase = true;
    environment.systemPackages = [
      wpaSupplicant
      pkgs.hostapd
      pkgs.iw
      pkgs.tcpdump
      # netlink_release.py's.
      pkgs.python3Minimal
      unitJob
    ];
  };

  testScript =
    { nodes, ... }:
    import ./lib/script.nix ./wpa-supplicant.py {
      inherit (wpaSupplicant.passthru.pin) version;
      mesh5 = "${mesh5}";
      mesh24 = "${mesh24}";
      obss_mesh = "${obssMesh}";
      neighbour_ap = "${neighbourAp}";
      obss_ap = "${obssAp}";
      unit_mesh24 = "${unitMesh24}";
      unit_mesh5 = "${unitMesh5}";
      radiod_dir = nodes.machine.skein.wpaSupplicant.configDirectory;
      slow_stop = "${slowStop}";
      no_job_timeout = "${noJobTimeout}";
      collect_failed = "${collectFailed}";
      netlink_release = "${./lib/netlink_release.py}";
      guest_files = "${./lib/guest_files.py}";
      journal = "${./lib/journal.py}";
    };
}
