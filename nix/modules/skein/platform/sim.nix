# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Platform sim (07 §1, 08 §2): a systemd-nspawn container inside simhost, with two mac80211_hwsim
# phys moved into its network namespace (S2.02). Lean (S1.12): no dashboard by default, and no Nix
# daemon, since the container shares simhost's /nix/store and a node never runs Nix (ADR-010).
# Further trimming is measured in S2.15b (#850), against the closure size reports.sim-node-closure
# gives.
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
    # The PTT stand-in's talkgroups 1–16 (ADR-121): RTP on 40000 + 2n and RTCP on the port after
    # (04 §9), which every node listens to, until pttd (A2) and radiod's nftables (S3.09).
    networking.firewall.allowedUDPPortRanges = [
      {
        from = 40002;
        to = 40033;
      }
    ];
  };
}
