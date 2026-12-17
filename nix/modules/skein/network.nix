# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Network options (07 §4): batman-adv, addressing, gateway and QoS caps. Implemented by
# skein-radiod (S3, S6); this file only declares the options.
{ lib, ... }:
let
  inherit (lib) mkOption types;
in
{
  options.skein = {
    batman = {
      origIntervalMs = mkOption {
        type = types.ints.positive;
        default = 1000;
        description = "OGM interval in ms (04 §5).";
      };
      elpIntervalMs = mkOption {
        type = types.ints.positive;
        default = 1000;
        description = "ELP interval in ms (04 §5).";
      };
      fastRepair = mkOption {
        type = types.bool;
        default = true;
        description = "Load the fast-repair patch behaviour (ADR-038 Part A).";
      };
    };

    network = {
      subnet = mkOption {
        type = types.str;
        default = "10.73.0.0/16";
        description = "Mesh subnet (04 §9).";
      };
      bridgeEth0 = mkOption {
        type = types.bool;
        default = false;
        description = "Bridge the Ethernet port into br0 (must be false on a gateway).";
      };
      serviceIp = mkOption {
        type = types.str;
        default = "10.73.255.254";
        description = "Anycast EUD service IP on br0 of every node, kept off bat0 (ADR-065).";
      };
    };

    gateway = {
      uplink = {
        enable = mkOption {
          type = types.bool;
          default = false;
          description = "Use the Ethernet port as WAN (DHCP client, NAT, batman gw_mode server).";
        };
        interface = mkOption {
          type = types.str;
          default = "eth0";
          description = "WAN interface.";
        };
      };
      bandwidth = mkOption {
        type = types.str;
        default = "10mbit/10mbit";
        description = "Bandwidth advertised by batman gw_mode server.";
      };
      health = {
        targets = mkOption {
          type = types.listOf types.str;
          default = [ ];
          description = "Two ping targets, set per deployment (07 §7.6).";
        };
        intervalS = mkOption {
          type = types.ints.positive;
          default = 5;
          description = "Uplink health check interval in seconds.";
        };
        failures = mkOption {
          type = types.ints.positive;
          default = 3;
          description = "Consecutive failures before the gateway is withdrawn.";
        };
        successes = mkOption {
          type = types.ints.positive;
          default = 3;
          description = "Consecutive successes before the gateway is restored.";
        };
      };
    };

    qos = {
      videoCapMbps = mkOption {
        type = types.ints.positive;
        default = 5;
        description = "Video ingress policer in Mb/s (04).";
      };
      bulkCapMbps = mkOption {
        type = types.ints.positive;
        default = 2;
        description = "Bulk (CS1) ingress policer in Mb/s (04).";
      };
    };
  };
}
