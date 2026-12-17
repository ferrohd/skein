# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Regulatory profile data (05 §2.1, §3) and the build-time checks on it (05 §4, ADR-072).
# risk:high — change values or checks only with an explicit owner decision (AGENTS.md).
{ config, lib, ... }:
let
  inherit (lib) mkOption types;
  cfg = config.skein;
  regulatory = import ../../lib/regulatory.nix { inherit lib; };

  nullOrNum = types.nullOr types.number;
  pair = types.addCheck (types.listOf types.ints.positive) (p: builtins.length p == 2) // {
    description = "pair of 5 GHz channel numbers [ primary secondary ]";
  };
  perBand =
    t:
    types.submodule {
      options = {
        mesh24 = mkOption { type = t; };
        mesh5 = mkOption { type = t; };
      };
    };

  # Fields shared by both bands (05 §2.1).
  bandCommon = {
    widthMHz = mkOption { type = types.enum [ 40 ]; };
    maxEirpDbm = mkOption { type = nullOrNum; };
    maxConductedDbm = mkOption {
      type = nullOrNum;
      default = null;
      description = "Conducted cap at the card port; null = none (etsi limits are EIRP only).";
    };
    dfs = mkOption { type = types.bool; };
    cacS = mkOption { type = types.ints.unsigned; };
  };

  # mesh24 has one fixed channel; mesh5 has a pair list and a selection rule (05 §2.1). Separate
  # types keep the other band's fields out.
  mesh24Type = types.submodule {
    options = bandCommon // {
      channel = mkOption {
        type = types.ints.between 1 13;
        description = "Primary 20 MHz channel; the 40 MHz pair is channel and channel + 4 (HT40+/HE40).";
      };
    };
  };
  mesh5Type = types.submodule {
    options = bandCommon // {
      allowedPairs = mkOption {
        type = types.listOf pair;
        description = "Allowed 40 MHz pairs [ primary secondary ] in canonical order (chan-seq-v1 input).";
      };
      channelSelection = mkOption {
        type = types.enum [ "hash(meshId)" ];
        description = "How the operating pair is chosen from allowedPairs (05 §3.4).";
      };
    };
  };

  profileType = types.submodule {
    options = {
      regdomain = mkOption { type = types.strMatching "[A-Z]{2}"; };
      regdb = mkOption {
        type = types.enum [
          "upstream"
          "skein-ham"
        ];
      };
      crypto = mkOption { type = types.bool; };
      callsignId = mkOption { type = types.bool; };
      hamTrafficWarning = mkOption { type = types.bool; };
      gatewayAllowed = mkOption { type = types.bool; };
      mountings = mkOption {
        type = types.submodule {
          options = {
            ground = mkOption { type = perBand types.bool; };
            uas = mkOption { type = perBand types.bool; };
          };
        };
        description = "Bands allowed per mounting class (ADR-058).";
      };
      bands = mkOption {
        type = types.submodule {
          options = {
            mesh24 = mkOption { type = mesh24Type; };
            mesh5 = mkOption { type = mesh5Type; };
          };
        };
      };
      mesh = mkOption {
        type = types.submodule {
          options = {
            beaconIntTU = mkOption { type = types.ints.positive; };
            basicRatesMbps = mkOption { type = types.listOf types.ints.positive; };
            mcastRateMbps = mkOption { type = types.ints.positive; };
            rssiThresholdDbm = mkOption { type = perBand types.int; };
            distanceM = mkOption { type = perBand types.ints.positive; };
            maxPeerLinks = mkOption { type = types.ints.positive; };
            plinkTimeouts = mkOption { type = types.ints.positive; };
            maxInactivityS = mkOption { type = types.ints.positive; };
          };
        };
        description = "802.11s link settings that are profile data (ADR-040).";
      };
      batman = mkOption {
        type = types.submodule {
          options = {
            origIntervalMs = mkOption { type = types.ints.positive; };
            elpIntervalMs = mkOption { type = perBand types.ints.positive; };
          };
        };
      };
      gossipIntervalS = mkOption { type = types.ints.positive; };
    };
  };
in
{
  options.skein = {
    # A closed set: v1 ships etsi only; fcc and ham-us are added here at L5 (05 §6).
    profiles = mkOption {
      type = types.submodule {
        options.etsi = mkOption { type = profileType; };
      };
      description = "Regulatory profiles shipped in the image (05). Every one is checked at build time.";
    };
    profile.data = mkOption {
      type = profileType;
      readOnly = true;
      description = "Data of the selected profile (skein.profile.default).";
    };
  };

  # The runtime may select any shipped profile (node.toml), so all of them are checked.
  config.assertions = lib.mkIf cfg.enable (
    map (r: {
      assertion = r.ok;
      message = "[${r.id}] ${r.message}";
    }) (regulatory.checkProfiles cfg.profiles)
  );

  config.skein = {
    profiles.etsi = {
      regdomain = "IT";
      regdb = "upstream";
      crypto = true;
      callsignId = false;
      hamTrafficWarning = false;
      gatewayAllowed = true;
      mountings = {
        ground = {
          mesh24 = true;
          mesh5 = true;
        };
        uas = {
          mesh24 = true;
          mesh5 = false;
        };
      };
      bands = {
        mesh24 = {
          channel = 1;
          widthMHz = 40;
          maxEirpDbm = 20;
          maxConductedDbm = null;
          dfs = false;
          cacS = 0;
        };
        mesh5 = {
          allowedPairs = [
            [
              100
              104
            ]
            [
              108
              112
            ]
            [
              132
              136
            ]
          ];
          channelSelection = "hash(meshId)";
          widthMHz = 40;
          maxEirpDbm = 27;
          maxConductedDbm = null;
          dfs = true;
          cacS = 60;
        };
      };
      mesh = {
        beaconIntTU = 200;
        basicRatesMbps = [
          6
          12
          24
        ];
        mcastRateMbps = 24;
        rssiThresholdDbm = {
          mesh24 = -80;
          mesh5 = -82;
        };
        distanceM = {
          mesh24 = 5000;
          mesh5 = 3000;
        };
        maxPeerLinks = 16;
        plinkTimeouts = 255;
        maxInactivityS = 30;
      };
      batman = {
        origIntervalMs = 1000;
        elpIntervalMs = {
          mesh24 = 1000;
          mesh5 = 1000;
        };
      };
      gossipIntervalS = 10;
    };

    profile.data = config.skein.profiles.${config.skein.profile.default};
  };
}
