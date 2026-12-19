# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `wpa-supplicant` (S1.10, ADR-084): Skein's wpa_supplicant forms the meshes of 04 §4 on
# mac80211_hwsim radios (channels=1, as DFS needs). Node A uses the radios in the root namespace,
# node B the ones moved into the namespace `b`, so traffic crosses the simulated air.
# - mesh5: SAE mesh on the DFS pair 100+104 after the 60-s CAC (patch 010);
# - mesh24: HE40 on channels 1+5 with noscan=1 despite a 2.4-GHz network inside the 40-MHz channel,
#   where the 20/40 coexistence rules would fall back to 20 MHz (backport 005 + patches 300/301);
# - mcast_rate=24 passed at mesh join and used on the air (patches 460/463);
# - fixed_freq=1 keeps the primary channel despite an access point on the secondary (patch 464).
# The radar move (011/012/013) is exercised by the dfs-radar scenario (S3.06).
{
  pkgs,
  kernelModule,
  wpaSupplicant,
}:
let
  # The settings of 04 §4 (radiod generates the real files, S3.04); test mesh ID and passphrase.
  meshConfig =
    {
      frequency,
      extra ? [ ],
      rssi,
    }:
    pkgs.writeText "mesh-${toString frequency}.conf" ''
      ctrl_interface=/run/wpa_supplicant
      country=IT
      user_mpm=1
      max_peer_links=16
      mesh_max_inactivity=30
      network={
          ssid="skein-test"
          mode=5
          frequency=${toString frequency}
          fixed_freq=1
          ht40=1
          he=1
          max_oper_chwidth=0
          ${builtins.concatStringsSep "\n    " extra}
          beacon_int=200
          mesh_basic_rates=60 120 240
          mcast_rate=24
          mesh_fwding=0
          mesh_rssi_threshold=${toString rssi}
          dot11MeshRetryTimeout=255
          dot11MeshConfirmTimeout=255
          dot11MeshHoldingTimeout=255
          key_mgmt=SAE
          sae_password="correct horse battery"
          pairwise=CCMP
          group=CCMP
          ieee80211w=2
      }
    '';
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
  nodes.machine = {
    imports = [ kernelModule ];
    # The stock signed wireless-regdb (05 §5.1).
    hardware.wirelessRegulatoryDatabase = true;
    environment.systemPackages = [
      wpaSupplicant
      pkgs.hostapd
      pkgs.iw
      pkgs.tcpdump
    ];
  };

  testScript = ''
    def start(ns, iface, config):
        prefix = f"ip netns exec {ns} " if ns else ""
        machine.succeed(
            f"{prefix}wpa_supplicant -B -dd -D nl80211 -i {iface} -c {config} -f /tmp/{iface}.log"
        )

    def info(ns, iface):
        prefix = f"ip netns exec {ns} " if ns else ""
        return machine.succeed(f"{prefix}iw dev {iface} info")

    machine.wait_for_unit("multi-user.target")

    with subtest("Skein's wpa_supplicant is the pinned release"):
        assert machine.succeed("wpa_supplicant -v").splitlines()[0] == "wpa_supplicant v${wpaSupplicant.passthru.pin.version}"

    with subtest("hwsim radios with DFS support, two in namespace b"):
        machine.succeed("modprobe mac80211_hwsim radios=7 channels=1", "iw reg set IT", "ip netns add b")
        machine.wait_until_succeeds("iw reg get | grep -q 'country IT: DFS-ETSI'", timeout=30)
        # wlan1 (mesh5) and wlan3 (mesh24) belong to node B.
        for iface in ("wlan1", "wlan3"):
            phy = machine.succeed(f"cat /sys/class/net/{iface}/phy80211/name").strip()
            machine.succeed(f"iw phy {phy} set netns name b")

    # nixpkgs' unprivileged-daemon patch puts wpa_cli's client socket in /run/wpa_supplicant/client
    # (created by NixOS's wireless service, which Skein does not use) and changes wpa_cli's default
    # control directory, so both are given here.
    machine.succeed("mkdir -p /run/wpa_supplicant/client")

    def cli(iface):
        return f"wpa_cli -p /run/wpa_supplicant -i {iface}"

    with subtest("mesh5 and mesh24 start on both nodes"):
        # nixpkgs' hostapd has no debug-file option (-f): wait for the interface to become an AP.
        machine.succeed("hostapd -B ${neighbourAp}")
        machine.wait_until_succeeds("iw dev wlan6 info | grep -q 'type AP'", timeout=30)
        start(None, "wlan0", "${mesh5}")
        start("b", "wlan1", "${mesh5}")
        start(None, "wlan2", "${mesh24}")
        start("b", "wlan3", "${mesh24}")
        for iface in ("wlan2", "wlan3"):
            machine.wait_until_succeeds(f"{cli(iface)} ping | grep -q PONG", timeout=30)
            machine.succeed(f"{cli(iface)} scan")
            machine.wait_until_succeeds(f"{cli(iface)} scan_results | grep -q neighbour", timeout=30)
            machine.succeed(f"{cli(iface)} enable_network 0")

    with subtest("mesh24: HE40 on channels 1+5 with noscan despite a neighbour network, SAE peers"):
        for ns, iface in ((None, "wlan2"), ("b", "wlan3")):
            machine.wait_until_succeeds(f"grep -q MESH-PEER-CONNECTED /tmp/{iface}.log", timeout=30)
            dev = info(ns, iface)
            assert "channel 1 (2412 MHz), width: 40 MHz, center1: 2422 MHz" in dev, dev
        machine.succeed(
            "ip addr add 198.51.100.1/24 dev wlan2",
            "ip -n b addr add 198.51.100.2/24 dev wlan3",
            "ip -n b link set lo up",
        )

    with subtest("mcast_rate=24 is passed at the mesh join and used on the air"):
        machine.succeed("grep -q 'mcast_rate=24.0' /tmp/wlan2.log")
        machine.succeed("ip link set hwsim0 up")
        machine.succeed(
            "timeout 20 tcpdump -i hwsim0 -e -n -c 1 -w /tmp/bcast.pcap"
            " 'type data and wlan addr1 ff:ff:ff:ff:ff:ff' >/dev/null 2>&1 &"
        )
        machine.sleep(1)
        # The first ping sends an ARP request: a broadcast data frame at the multicast rate.
        machine.wait_until_succeeds("ping -c 1 -W 1 198.51.100.2", timeout=30)
        machine.wait_until_succeeds("test -s /tmp/bcast.pcap", timeout=20)
        frame = machine.succeed("tcpdump -r /tmp/bcast.pcap -e -n 2>/dev/null")
        assert "24.0 Mb/s" in frame, frame

    with subtest("mesh5: CAC on the DFS pair 100+104, then SAE peers at 40 MHz"):
        for iface in ("wlan0", "wlan1"):
            machine.wait_until_succeeds(f"grep -q 'DFS-CAC-START freq=5500' /tmp/{iface}.log", timeout=30)
        # The CAC lasts 60 s (ETSI, non-weather-radar channel).
        for ns, iface in ((None, "wlan0"), ("b", "wlan1")):
            machine.wait_until_succeeds(f"grep -q 'DFS-CAC-COMPLETED success=1' /tmp/{iface}.log", timeout=90)
            machine.wait_until_succeeds(f"grep -q MESH-PEER-CONNECTED /tmp/{iface}.log", timeout=30)
            dev = info(ns, iface)
            assert "channel 100 (5500 MHz), width: 40 MHz, center1: 5510 MHz" in dev, dev
        machine.succeed("ip addr add 192.0.2.1/24 dev wlan0", "ip -n b addr add 192.0.2.2/24 dev wlan1")
        machine.wait_until_succeeds("ping -c 1 -W 1 192.0.2.2", timeout=30)

    with subtest("fixed_freq=1 keeps the primary channel despite an access point on the secondary"):
        machine.succeed("hostapd -B ${obssAp}")
        machine.wait_until_succeeds("iw dev wlan5 info | grep -q 'type AP'", timeout=30)
        start(None, "wlan4", "${obssMesh}")
        machine.wait_until_succeeds(f"{cli('wlan4')} ping | grep -q PONG", timeout=30)
        machine.succeed(f"{cli('wlan4')} scan")
        machine.wait_until_succeeds(f"{cli('wlan4')} scan_results | grep -q obss", timeout=30)
        machine.succeed(f"{cli('wlan4')} enable_network 0")
        machine.wait_until_succeeds("grep -q MESH-GROUP-STARTED /tmp/wlan4.log", timeout=30)
        dev = info(None, "wlan4")
        assert "channel 36 (5180 MHz), width: 40 MHz, center1: 5190 MHz" in dev, dev
  '';
}
