# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The wpa_supplicant configuration of a Skein mesh in the VM tests: the settings of 04 §4.1 (radiod
# generates the real files, S3.04), with a test mesh ID and passphrase. Used by the VM tests
# `wpa-supplicant` and `wmediumd`.
{ pkgs }:
{
  frequency,
  rssi,
  extra ? [ ],
  ssid ? "skein-test",
}:
pkgs.writeText "mesh-${toString frequency}.conf" ''
  ctrl_interface=/run/wpa_supplicant
  country=IT
  user_mpm=1
  max_peer_links=16
  mesh_max_inactivity=30
  network={
      ssid="${ssid}"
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
''
