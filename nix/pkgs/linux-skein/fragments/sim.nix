# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Simulator (08 §2): nodes are containers in their own network namespaces; the EUD of a sim node is
# a veth namespace (07 §1). mac80211_hwsim is in wifi.nix.
{ lib, ... }:
let
  inherit (lib.kernel) yes module;
in
{
  NET_NS = yes;
  VETH = module;
}
