# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Platform sim (07 §1, 08 §2): a systemd-nspawn container inside simhost, with two mac80211_hwsim
# phys moved into its network namespace (S2.02). Lean (S1.12): no dashboard by default, and no Nix
# daemon, since the container shares simhost's /nix/store and a node never runs Nix (ADR-010).
# Further trimming is measured in S2.15, against the closure size checks.sim-node-closure reports.
# No DHCP client on every interface (`networking.useDHCP`): a sim node's radios and EUD port get no
# address from DHCP, and dhcpcd held each container's boot for 30 s (ADR-090, ADR-098). A gateway's
# WAN gets its own configuration (S6).
{ config, lib, ... }:
let
  cfg = config.skein;
in
{
  config = lib.mkIf (cfg.enable && cfg.platform == "sim") {
    boot.isContainer = true;
    nix.enable = false;
    networking.useDHCP = lib.mkDefault false;
    skein.services.dashboard.enable = lib.mkDefault false;
  };
}
