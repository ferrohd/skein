# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Structural types of a regulatory profile (05 §2.1). Shared by the NixOS module
# (nix/modules/skein/profiles.nix) and the tests; skein-common parses the resulting profiles.json
# (shape kept in sync by checks.rust-fixtures, ADR-076, ADR-077). risk:high.
{ lib }:
let
  inherit (lib) mkOption types;

  nullOrNum = types.nullOr types.number;
  # 5 GHz channel numbers 1–200 (IEEE 802.11-2020 Annex E: centre 5000 + 5n MHz).
  channel5 = types.ints.between 1 200;
  pair = types.addCheck (types.listOf channel5) (p: builtins.length p == 2) // {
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
        description = "Bands allowed per mounting class (ADR-055).";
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
            basicRatesMbps = mkOption { type = types.nonEmptyListOf types.ints.positive; };
            mcastRateMbps = mkOption { type = types.ints.positive; };
            rssiThresholdDbm = mkOption { type = perBand types.int; };
            distanceM = mkOption { type = perBand types.ints.positive; };
            maxPeerLinks = mkOption { type = types.ints.positive; };
            plinkTimeouts = mkOption {
              type = types.ints.positive;
              description = "Peer-link retry, confirm and holding timeouts in milliseconds, one value for the three (wpa_supplicant dot11Mesh*Timeout).";
            };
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
  inherit profileType;

  # The shipped profiles: a closed set (v1: etsi; fcc and ham-us are added at L5, 05 §6).
  profilesType = types.submodule {
    options.etsi = mkOption { type = profileType; };
  };
}
