# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein NixOS module (07 §4): node identity, platform, profile and mounting selection, SSH and the
# read-only defaults file /etc/skein/defaults.toml. Runtime overrides live in /persist/skein/node.toml
# (07 §9); skein-common merges and validates both (S1.04).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib) mkOption types;
  cfg = config.skein;
in
{
  imports = [
    ../linux-skein.nix
    ../batman-adv.nix
    ./profiles.nix
    ./radios.nix
    ./network.nix
    ./media.nix
    ./services.nix
  ];

  options.skein = {
    enable = lib.mkEnableOption "the Skein MANET node";

    platform = mkOption {
      type = types.enum [
        "sim"
        "x86-bench"
        "evk"
        "carrier-reva"
      ];
      description = "Hardware platform (07 §1); selects the platform module.";
    };

    node = {
      idDefault = mkOption {
        type = types.nullOr (types.ints.between 1 254);
        default = null;
        description = "Node ID N (10.73.N.x). null: set at provisioning in node.toml; no band runs without one (ADR-079).";
      };
      hostnamePrefix = mkOption {
        type = types.str;
        default = "skein";
        description = "Prefix of the runtime hostname (<prefix>-<N>).";
      };
    };

    profile.default = mkOption {
      type = types.enum [ "etsi" ];
      default = "etsi";
      description = "Regulatory profile (05). Only etsi in v1; fcc and ham-us arrive with L5.";
    };

    mounting.default = mkOption {
      type = types.nullOr (
        types.enum [
          "ground"
          "uas"
        ]
      );
      default = null;
      description = "Mounting class (ADR-058). null: unset, mesh5 stays down until the operator sets it.";
    };

    gossip.hmac = mkOption {
      type = types.bool;
      default = true;
      description = "Whole-packet HMAC on gossip (ADR-060); disabled only in ham profiles (L5).";
    };

    cot = {
      format = mkOption {
        type = types.enum [
          "protobuf"
          "xml"
        ];
        default = "protobuf";
        description = "CoT mesh format (TAK protobuf; per-node switch to XML).";
      };
      tcpPort = mkOption {
        type = types.port;
        default = 8087;
        description = "CoT TCP streaming port on the service IP (ADR-065).";
      };
    };

    eud = {
      defaultRoute = mkOption {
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

    ssh = {
      user = mkOption {
        type = types.strMatching "[a-z_][a-z0-9_-]*";
        default = "admin";
        description = "Dedicated SSH login (ADR-071): key-only, wheel with passwordless sudo; root cannot log in over SSH.";
      };
      authorizedKeys = mkOption {
        type = types.listOf types.str;
        default = [ ];
        description = "Public keys allowed to log in as skein.ssh.user.";
      };
    };

    defaults = mkOption {
      type = types.attrs;
      readOnly = true;
      description = "Content of /etc/skein/defaults.toml (same schema as node.toml, 07 §9).";
    };
  };

  config = lib.mkIf cfg.enable {
    # A Skein node boots linux-skein and loads the pinned batman-adv (07 §5.1, §5.2).
    skein.kernel.enable = lib.mkDefault true;
    skein.batman.enable = lib.mkDefault true;

    skein.defaults = {
      node = {
        profile = cfg.profile.default;
      }
      // lib.optionalAttrs (cfg.node.idDefault != null) { id = cfg.node.idDefault; }
      // lib.optionalAttrs (cfg.mounting.default != null) { mounting = cfg.mounting.default; };
      radio = lib.mapAttrs (_: band: {
        # Image-only key (ADR-077): node.toml cannot set it.
        enabled = band.enable;
        antenna_gain_dbi = band.antennaGainDbi;
        feed_loss_db = band.feedLossDb;
      }) { inherit (cfg.radios.wifi) mesh24 mesh5; };
      cot.format = cfg.cot.format;
      audio.accessory_power = cfg.audio.accessoryPower;
      video.high_mode = cfg.video.highMode;
      qos = {
        video_cap_mbps = cfg.qos.videoCapMbps;
        bulk_cap_mbps = cfg.qos.bulkCapMbps;
      };
      gateway = {
        uplink_enabled = cfg.gateway.uplink.enable;
        inherit (cfg.gateway) bandwidth;
        health_targets = cfg.gateway.health.targets;
      };
      eud = {
        default_route = cfg.eud.defaultRoute;
        inherit (cfg.eud) nmea;
      };
    };

    environment.etc."skein/defaults.toml".source =
      (pkgs.formats.toml { }).generate "skein-defaults.toml"
        cfg.defaults;

    services.openssh = {
      enable = true;
      settings = {
        PasswordAuthentication = false;
        KbdInteractiveAuthentication = false;
        PermitRootLogin = "no";
        AllowUsers = [ cfg.ssh.user ];
      };
    };
    users.users.${cfg.ssh.user} = {
      isNormalUser = true;
      description = "Skein SSH administrator";
      extraGroups = [ "wheel" ];
      openssh.authorizedKeys.keys = cfg.ssh.authorizedKeys;
    };
    # The admin account has no password (key-only), so sudo cannot ask for one.
    security.sudo.wheelNeedsPassword = false;
  };
}
