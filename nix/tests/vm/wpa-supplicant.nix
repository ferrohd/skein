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
# Script: wpa-supplicant.py.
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
    skein.kernel.enable = true;
    # The stock signed wireless-regdb (05 §5.1).
    hardware.wirelessRegulatoryDatabase = true;
    environment.systemPackages = [
      wpaSupplicant
      pkgs.hostapd
      pkgs.iw
      pkgs.tcpdump
    ];
  };

  testScript = import ./script.nix ./wpa-supplicant.py {
    inherit (wpaSupplicant.passthru.pin) version;
    mesh5 = "${mesh5}";
    mesh24 = "${mesh24}";
    obss_mesh = "${obssMesh}";
    neighbour_ap = "${neighbourAp}";
    obss_ap = "${obssAp}";
  };
}
