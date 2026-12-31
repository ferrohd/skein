# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Node settings (07 §4, §9, ADR-085 item 1): `skein.settings` has exactly the keys of
# /etc/skein/defaults.toml, under the same names, and the module writes that file from it. The
# schema is closed: an unknown key fails the build, as node.toml's strict parser fails on the node
# (ADR-076). Every key can be overridden in /persist/skein/node.toml except radio.<band>.enabled,
# which is image-only (ADR-077); skein-settings merges both and skein-config validates them (S1.04b,
# ADR-190). The service sections (cot, audio, video, qos, gateway, eud) get stricter types with the
# task that types them in its service's crate (ADR-085 item 3, ADR-076 item 7).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib) mkOption types;
  cfg = config.skein;
  band = name: {
    enabled = mkOption {
      type = types.bool;
      default = true;
      description = "Run the ${name} mesh interface. Image-only: node.toml cannot set it (ADR-077).";
    };
    antenna_gain_dbi = mkOption {
      type = types.float;
      default = 5.0;
      description = "Antenna gain in dBi (≥ 0; bundled antennas, 07 §4).";
    };
    feed_loss_db = mkOption {
      type = types.float;
      default = 0.0;
      description = "Feed-line loss in dB (≥ 0; values above 3 dB count as 3 dB, ADR-060).";
    };
  };
in
{
  options.skein.settings = {
    node = {
      id = mkOption {
        type = types.nullOr (types.ints.between 1 254);
        default = null;
        description = "Node ID N (10.73.N.x). null: not written; set at provisioning in node.toml, and no band runs without one (ADR-079).";
      };
      profile = mkOption {
        type = types.enum [ "etsi" ];
        default = "etsi";
        description = "Regulatory profile (05). Only etsi in v1; fcc and ham-us arrive with L5.";
      };
      mounting = mkOption {
        type = types.nullOr (
          types.enum [
            "ground"
            "uas"
          ]
        );
        default = null;
        description = "Mounting class (ADR-055). null: not written; mesh5 stays down until the operator sets it.";
      };
    };

    radio = {
      mesh24 = band "2.4 GHz (mesh24)";
      mesh5 = band "5 GHz DFS (mesh5)";
    };

    cot.format = mkOption {
      type = types.enum [
        "protobuf"
        "xml"
      ];
      default = "protobuf";
      description = "CoT mesh format (TAK protobuf; per-node switch to XML).";
    };

    audio.accessory_power = mkOption {
      type = types.bool;
      default = false;
      description = "3.3 V accessory power on the NATO 6-pin connector (ADR-066), off by default (ADR-070 D4).";
    };

    video.high_mode = mkOption {
      type = types.enum [
        "1080p30"
        "720p60"
      ];
      default = "1080p30";
      description = "HQ rendition per source, both 3 Mb/s; LQ is fixed (ADR-064).";
    };

    qos = {
      video_cap_mbps = mkOption {
        type = types.ints.positive;
        default = 5;
        description = "Video ingress policer in Mb/s (04).";
      };
      bulk_cap_mbps = mkOption {
        type = types.ints.positive;
        default = 2;
        description = "Bulk (CS1) ingress policer in Mb/s (04).";
      };
    };

    gateway = {
      uplink_enabled = mkOption {
        type = types.bool;
        default = false;
        description = "Use the Ethernet port as WAN (DHCP client, NAT, batman gw_mode server); eth0 is never bridged.";
      };
      bandwidth = mkOption {
        type = types.str;
        default = "10mbit/10mbit";
        description = "Bandwidth advertised by batman gw_mode server.";
      };
      health_targets = mkOption {
        type = types.listOf types.str;
        default = [ ];
        description = "Two ping targets, set per deployment (07 §7.6).";
      };
    };

    eud = {
      default_route = mkOption {
        type = types.bool;
        default = false;
        description = "false: DHCP without options 3/6; true: option 3 only, EUD internet via the selected gateway.";
      };
      nmea = mkOption {
        type = types.bool;
        default = true;
        description = "NMEA GGA+RMC to an Android EUD on UDP 4349 (ADR-070 D5).";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    environment.etc."skein/defaults.toml".source =
      (pkgs.formats.toml { }).generate "skein-defaults.toml"
        (lib.filterAttrsRecursive (_: value: value != null) cfg.settings);
  };
}
