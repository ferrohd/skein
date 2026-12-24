# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Regulatory profile data (05 §2.1, §3) and the build-time checks on it (05 §4, ADR-072).
# risk:high — change values or checks only with an explicit owner decision (AGENTS.md).
{
  config,
  options,
  lib,
  ...
}:
let
  inherit (lib) mkOption;
  cfg = config.skein;
  regulatory = import ../../lib/regulatory.nix { inherit lib; };
  inherit (import ../../lib/profile-types.nix { inherit lib; }) profileType profilesType;

  # The seal (ADR-085 item 4, ADR-122). `readOnly` counts the definitions of an option, not its
  # declarations: a second `mkOption` merges into this one, and the `config` of its submodule
  # changes the data without defining the option, `lib.mkForce` included. So the value can only be
  # read if this file alone declares the option and every definition comes from where `definers`
  # allows. Files are compared whole, as the module system records them (`toString` of the path
  # each module was imported from), so a profiles.nix elsewhere is another file.
  here = toString ./profiles.nix;
  tests = toString ../../tests + "/";
  onlyHere = {
    allows = file: file == here;
    text = here;
  };
  # The policy of checks.profile-data-sealed: this file, or a test under nix/tests/.
  hereOrTests = {
    allows = file: file == here || lib.hasPrefix tests file;
    text = "${here}, or in ${tests} by a test that replaces its data module";
  };
  seal =
    definers: opt: value:
    let
      name = "`${lib.showOption opt.loc}'";
      strangers = lib.filter (file: !definers.allows file) opt.files;
      list = lib.concatStringsSep ", ";
    in
    if opt.declarations != [ here ] then
      throw "Profile data is sealed (ADR-085 item 4, ADR-122): ${name} may be declared only in ${here}, but it is declared in: ${list opt.declarations}"
    else if strangers != [ ] then
      throw "Profile data is sealed (ADR-085 item 4, ADR-122): ${name} may be defined only in ${definers.text}, but it is defined in: ${list strangers}"
    else
      value;

  # The shipped profile data, defined once (ADR-085 item 4). `skein.profiles` is read-only, so any
  # other definition fails evaluation, `lib.mkForce` included: no host can change a profile. The
  # regulatory eval tests replace this module with `disabledModules = [ { key = "skein/profiles-data"; } ]`
  # and their own definition, from their file under nix/tests/ (`_file`), the only other place the
  # seal accepts; checks.profile-data-sealed fails if the key appears in any other Nix file.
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
      apply = seal hereOrTests options.skein.profiles;
      description = "Regulatory profiles shipped in the image (05). Read-only and sealed: declared and defined once, here (ADR-085, ADR-122). Every one is checked at build time.";
    };
    profile.data = mkOption {
      type = profileType;
      readOnly = true;
      apply = seal onlyHere options.skein.profile.data;
      description = "Data of the selected profile (skein.settings.node.profile). Read-only and sealed like skein.profiles.";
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
