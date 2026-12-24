# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Structural types of a regulatory profile (05 §2.1). Shared by the NixOS module
# (nix/modules/skein/profiles.nix) and the tests; skein-common parses the resulting profiles.json
# (shape kept in sync by checks.rust-fixtures, ADR-076, ADR-077). risk:high.
{ lib }:
let
  inherit (builtins)
    all
    elemAt
    isInt
    length
    ;
  inherit (lib) mkOption types;

  nullOrNum = types.nullOr types.number;
  # 5 GHz channel numbers 1–200 (IEEE 802.11-2020 Annex E: centre 5000 + 5n MHz).
  channel5 = types.ints.between 1 200;

  # 40 MHz raster in 5 GHz (IEEE 802.11-2020 Annex E; 05 §4 conventions, ADR-072): the lower 20 MHz
  # channel is 36 + 8k (36–140) or 149 + 8k (149–173).
  onRaster40 =
    n:
    (n >= 36 && n <= 140 && lib.mod (n - 36) 8 == 0)
    || (n >= 149 && n <= 173 && lib.mod (n - 149) 8 == 0);

  # The structure of `allowedPairs`, for every profile: the rules skein-common's parser applies
  # (`Pair40` in crates/skein-common/src/regulatory/freq.rs, `AllowedPairs` in
  # crates/skein-common/src/regulatory/profile/band.rs), so a profile Nix accepts also parses on the
  # node. A2 adds the etsi policy (05 §4; owner decision on #312, item 2).
  #
  # A pair is [ n, n + 4 ], primary below secondary (HT40+/HE40, `ht40=1` in 04 §4), with n on the
  # raster (05 §3.2, §4 conventions). The check sees the value as written, before the element type
  # checks the channels, hence `isInt`.
  pair =
    types.addCheck (types.listOf channel5) (
      p: length p == 2 && all isInt p && elemAt p 1 == elemAt p 0 + 4 && onRaster40 (elemAt p 0)
    )
    // {
      description = "40 MHz pair [ primary secondary ] of 5 GHz channels: secondary = primary + 4, primary on the 802.11 raster (36 + 8k up to 140, 149 + 8k up to 173)";
    };
  # Non-empty and without duplicates, in any order (Rust sorts by primary channel, ADR-078). A
  # duplicate would double that pair's chance of coming first in chan-seq-v1 (A-REG-2, ADR-072
  # item 4). addCheck sees each definition alone, and definitions merged from two modules, a
  # mkMerge or a declaration merge could repeat a pair that none of them repeats, so the list has
  # exactly one definition (ADR-085 item 4, ADR-123).
  allowedPairs =
    types.unique
      {
        message = "A profile's allowedPairs is one list in one definition (ADR-085 item 4, ADR-123): merged definitions could repeat a pair that none of them repeats, and a duplicate biases chan-seq-v1 (A-REG-2).";
      }
      (
        types.addCheck (types.nonEmptyListOf pair) lib.allUnique
        // {
          description = "non-empty list without duplicates of (${pair.description})";
        }
      );
  perBand =
    t:
    types.submodule {
      options = {
        mesh24 = mkOption { type = t; };
        mesh5 = mkOption { type = t; };
      };
    };

  # Fields shared by both bands (05 §2.1). The width, like mesh5's selection rule below, is the
  # type's for every profile, as in skein-common's parser; no check repeats it (05 §4, ADR-123).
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
        type = allowedPairs;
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
