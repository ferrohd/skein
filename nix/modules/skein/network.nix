# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Network image options (07 §4): batman-adv, addressing and the gateway's WAN and health check.
# Implemented by skein-radiod (S3, S6); this file only declares the options. The gateway switch,
# its bandwidth and ping targets and the QoS caps are node settings (settings.nix, ADR-085).
{ config, lib, ... }:
let
  inherit (lib) mkOption types;
  profileBatman = config.skein.profile.data.batman;
in
{
  options.skein = {
    batman = {
      origIntervalMs = mkOption {
        type = types.ints.positive;
        default = profileBatman.origIntervalMs;
        defaultText = lib.literalExpression "config.skein.profile.data.batman.origIntervalMs";
        description = "OGM interval in ms (04 §5); default from the profile (05 §2.1).";
      };
      elpIntervalMs = {
        mesh24 = mkOption {
          type = types.ints.positive;
          default = profileBatman.elpIntervalMs.mesh24;
          defaultText = lib.literalExpression "config.skein.profile.data.batman.elpIntervalMs.mesh24";
          description = "ELP interval on mesh24 in ms; default from the profile (05 §2.1).";
        };
        mesh5 = mkOption {
          type = types.ints.positive;
          default = profileBatman.elpIntervalMs.mesh5;
          defaultText = lib.literalExpression "config.skein.profile.data.batman.elpIntervalMs.mesh5";
          description = "ELP interval on mesh5 in ms; default from the profile (05 §2.1).";
        };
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
      uplink.interface = mkOption {
        type = types.str;
        default = "eth0";
        description = "WAN interface (skein.settings.gateway.uplink_enabled).";
      };
      health = {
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
  };
}
