# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Regulatory profile data (05 §2.1, §3). risk:high — change values only with an explicit owner
# decision (AGENTS.md). Assertions on this data: S1.03 (05 §4).
{ config, lib, ... }:
let
  inherit (lib) mkOption types;

  nullOrNum = types.nullOr types.number;
  pair = types.addCheck (types.listOf types.ints.positive) (p: builtins.length p == 2);
  perBand =
    t:
    types.submodule {
      options = {
        mesh24 = mkOption { type = t; };
        mesh5 = mkOption { type = t; };
      };
    };

  bandType = types.submodule {
    options = {
      channel = mkOption {
        type = types.nullOr types.ints.positive;
        default = null;
        description = "Fixed primary 20 MHz channel; the 40 MHz pair is channel and channel + 4. null: from allowedPairs.";
      };
      allowedPairs = mkOption {
        type = types.listOf pair;
        default = [ ];
        description = "Allowed 40 MHz pairs [ primary secondary ] in canonical order (chan-seq-v1 input).";
      };
      channelSelection = mkOption {
        type = types.nullOr (types.enum [ "hash(meshId)" ]);
        default = null;
        description = "How the operating pair is chosen from allowedPairs (05 §3.4).";
      };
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
        type = types.attrsOf (perBand types.bool);
        description = "Bands allowed per mounting class (ground, uas).";
      };
      bands = mkOption { type = perBand bandType; };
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
    profiles = mkOption {
      type = types.attrsOf profileType;
      description = "Regulatory profiles by name (05). v1 ships etsi only.";
    };
    profile.data = mkOption {
      type = profileType;
      readOnly = true;
      description = "Data of the selected profile (skein.profile.default).";
    };
  };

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
