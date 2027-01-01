# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The simulator's mac80211_hwsim (08 §2.1, ADR-088): the module of the kernel it is built for, from
# that kernel's own source (../in-tree-module.nix), with Skein's patches: A-MPDU tx status, so rate
# control keeps learning once a Block Ack session starts; frames through the TXQ scheduler
# (ADR-139); short control frames from wmediumd (ADR-164); and a TBTT beaconed once when mesh
# synchronisation sets the TSF back (ADR-174). Call with the kernel's package set (scope:
# `hwsimFor`).
{ callPackage }:
callPackage ../in-tree-module.nix { } {
  pname = "mac80211-hwsim-skein";
  dir = "drivers/net/wireless/virtual";
  module = "mac80211_hwsim";
  patches = [
    ./patches/0001-wifi-mac80211_hwsim-report-A-MPDU-tx-status.patch
    ./patches/0002-wifi-mac80211_hwsim-take-frames-through-the-TXQ-scheduler.patch
    ./patches/0003-wifi-mac80211_hwsim-take-short-control-frames-from-userspace.patch
    ./patches/0004-wifi-mac80211_hwsim-beacon-a-TBTT-once-when-the-TSF-is-set-back.patch
  ];
  config = [
    "CONFIG_MAC80211_HWSIM=m"
    # The directory's other module.
    "CONFIG_VIRT_WIFI="
  ];
  description = "mac80211_hwsim with Skein's patches, for the simulator (ADR-088)";
}
