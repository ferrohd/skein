# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein NixOS module (07 §4): platform, SSH and the image options of the other modules; the node
# settings and /etc/skein/defaults.toml are in settings.nix (ADR-085).
#
# A function of `rustInputs`, the flake inputs the crates need, applied by the flake with
# `lib.modules.importApply` (ADR-099). The modules below get Skein's package scope as the module
# argument `skeinPkgs`, built from the configuration's own nixpkgs, crates included; a package
# option defaults to it (ADR-085 item 7).
{ rustInputs }:
{
  config,
  options,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib) mkOption types;
  cfg = config.skein;
  pending = import ../../lib/pending.nix { inherit lib; };
in
{
  imports = [
    ../linux-skein.nix
    ../batman-adv.nix
    ./profiles.nix
    ./settings.nix
    ./radios.nix
    ./network.nix
    ./services.nix
    ./platform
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

    gossip.hmac = mkOption {
      type = types.bool;
      default = true;
      description = "Whole-packet HMAC on gossip (ADR-060); disabled only in ham profiles (L5).";
    };

    cot.tcpPort = mkOption {
      type = types.port;
      default = 8087;
      description = "CoT TCP streaming port on the service IP (ADR-065).";
    };

    ssh = {
      user = mkOption {
        type = types.strMatching "[a-z_][a-z0-9_-]*";
        default = "admin";
        description = "Dedicated SSH login (ADR-071): key-only, wheel with passwordless sudo; root cannot log in over SSH.";
      };
      authorizedKeys = mkOption {
        type = types.listOf types.singleLineStr;
        default = [ ];
        description = "Public keys allowed to log in as skein.ssh.user.";
      };
    };

  };

  config = lib.mkMerge [
    { _module.args.skeinPkgs = import ../../pkgs { inherit pkgs rustInputs; }; }
    (lib.mkIf cfg.enable {
      # A Skein node boots linux-skein and loads the pinned batman-adv (07 §5.1, §5.2).
      skein.kernel.enable = lib.mkDefault true;
      skein.batman.enable = lib.mkDefault true;

      # Options set but not implemented yet (nix/lib/pending.nix).
      warnings = pending.warnings options config;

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
    })
  ];
}
