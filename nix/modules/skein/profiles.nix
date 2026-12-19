# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Regulatory profile data (05 §2.1, §3) and the build-time checks on it (05 §4, ADR-072).
# risk:high — change values or checks only with an explicit owner decision (AGENTS.md).
{ config, lib, ... }:
let
  inherit (lib) mkOption;
  cfg = config.skein;
  regulatory = import ../../lib/regulatory.nix { inherit lib; };
  inherit (import ../../lib/profile-types.nix { inherit lib; }) profileType profilesType;

  # The shipped profile data, defined once (ADR-085 item 4). `skein.profiles` is read-only, so any
  # other definition fails evaluation, `lib.mkForce` included: no host can change a profile. The
  # regulatory eval tests replace this module with `disabledModules = [ { key = "skein/profiles-data"; } ]`;
  # checks.profile-data-sealed fails if the key appears in any other Nix file.
  shipped = {
    key = "skein/profiles-data";
    config.skein.profiles.etsi = {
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
  };
in
{
  imports = [ shipped ];

  options.skein = {
    # A closed set: v1 ships etsi only; fcc and ham-us are added here at L5 (05 §6).
    profiles = mkOption {
      type = profilesType;
      readOnly = true;
      description = "Regulatory profiles shipped in the image (05). Read-only: defined once, here (ADR-085). Every one is checked at build time.";
    };
    profile.data = mkOption {
      type = profileType;
      readOnly = true;
      description = "Data of the selected profile (skein.settings.node.profile).";
    };
  };

  # The runtime may select any shipped profile (node.toml), so all of them are checked.
  config.assertions = lib.mkIf cfg.enable (
    map (r: {
      assertion = r.ok;
      message = "[${r.id}] ${r.message}";
    }) (regulatory.checkProfiles cfg.profiles)
  );

  # The runtime reads the shipped (build-checked) profiles from here; it does not re-check them (ADR-076).
  config.environment.etc."skein/profiles.json" = lib.mkIf cfg.enable {
    text = builtins.toJSON cfg.profiles;
  };

  config.skein.profile.data = config.skein.profiles.${config.skein.settings.node.profile};
}
