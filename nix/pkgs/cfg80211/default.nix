# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's cfg80211 (ADR-109): the module of the kernel it is built for, from that kernel's own
# source (../in-tree-module.nix), with Skein's patches:
# - 0001 shares DFS state only among the wiphys of one network namespace, so the simulator's nodes,
#   one namespace each in one kernel, keep their own CAC and radar (08 §2.2; ADR-109);
# - 0002 accepts a mesh point's IGTKs again (key indexes 4 and 5), which Linux refuses since 7.3, so
#   PMF protects the mesh's group-addressed management frames (04 §4.1; ADR-131). Dropped once
#   the kernel has the fix.
# - 0003 acts on a released netlink socket only in its own network namespace, so a supplicant that
#   exits on one simulator node no longer takes another node's mesh down when their sockets have
#   the same port ID (ADR-160). Dropped once the kernel has the fix.
# Call with the kernel's package set (scope: `cfg80211For`). The rest equals the in-tree module,
# regdb certificates included.
{ callPackage }:
callPackage ../in-tree-module.nix { } {
  pname = "cfg80211-skein";
  dir = "net/wireless";
  module = "cfg80211";
  patches = [
    ./patches/0001-wifi-cfg80211-share-DFS-state-only-within-a-network-namespace.patch
    ./patches/0002-wifi-cfg80211-allow-IGTK-key-indexes-on-mesh-points.patch
    ./patches/0003-wifi-nl80211-match-a-released-socket-only-in-its-network-namespace.patch
  ];
  config = [
    "CONFIG_CFG80211=m"
    # The directory's parts built into the kernel itself, which a module build must not make again.
    "CONFIG_WEXT_CORE="
    "CONFIG_WEXT_PROC="
    "CONFIG_WEXT_PRIV="
  ];
  description = "cfg80211 with Skein's patches: DFS state and released sockets per network namespace, mesh IGTKs (ADR-109, ADR-131, ADR-160)";
}
