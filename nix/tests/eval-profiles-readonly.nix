# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.19, ADR-085 item 4, ADR-122): profile data is read-only and sealed. A module that
# defines any field of skein.profiles fails evaluation, lib.mkForce included and even with the
# shipped value; so does one that declares skein.profiles or skein.profile.data again, whatever its
# submodule sets, or that replaces the keyed data module from outside nix/tests/. A test that
# replaces the data module from its own file (`_file`) evaluates.
{
  pkgs,
  lib,
  nixosConfiguration,
}:
let
  shipped = nixosConfiguration.config.skein.profiles.etsi;
  # Each case reads skein.profiles unless it says otherwise, so the seal is what refuses it: read
  # deeply, skein.profile.data would reject a duplicate pair by its own type.
  evaluates =
    {
      module,
      read ? skein: skein.profiles,
      ...
    }:
    let
      inherit ((nixosConfiguration.extendModules { modules = [ module ]; }).config) skein;
    in
    (builtins.tryEval (builtins.deepSeq (read skein) true)).success;
  redeclare = type: { options.skein.profiles = lib.mkOption { inherit type; }; };

  cases = [
    {
      name = "the shipped data alone";
      module = { };
      want = true;
    }
    {
      name = "the shipped data alone, as the selected profile";
      module = { };
      read = skein: skein.profile.data;
      want = true;
    }
    {
      name = "a host sets a field";
      module.skein.profiles.etsi.mesh.beaconIntTU = 100;
      want = false;
    }
    {
      name = "a host sets a field with mkForce";
      module.skein.profiles.etsi.bands.mesh5.maxEirpDbm = lib.mkForce 30;
      want = false;
    }
    {
      name = "a host replaces the profile with mkForce";
      module.skein.profiles.etsi = lib.mkForce shipped;
      want = false;
    }
    {
      name = "a host sets a field to its shipped value";
      module.skein.profiles.etsi.regdomain = "IT";
      want = false;
    }
    {
      name = "a module declares the option again and adds a pair in its submodule";
      module = redeclare (
        lib.types.submodule {
          config.etsi.bands.mesh5.allowedPairs = [
            [
              100
              104
            ]
          ];
        }
      );
      want = false;
    }
    {
      name = "a module declares the option again and sets a field with mkForce in its submodule";
      module = redeclare (lib.types.submodule { config.etsi.bands.mesh24.maxEirpDbm = lib.mkForce 10; });
      want = false;
    }
    {
      name = "a module declares the option again, adding nothing";
      module.options.skein.profiles = lib.mkOption { };
      want = false;
    }
    {
      name = "a module declares the option again under the data module's file name";
      module = redeclare (lib.types.submodule { config.etsi.mesh.beaconIntTU = lib.mkForce 100; }) // {
        _file = ../modules/skein/profiles.nix;
      };
      want = false;
    }
    {
      name = "a module declares the selected profile again and sets a field with mkForce in its submodule";
      module.options.skein.profile.data = lib.mkOption {
        type = lib.types.submodule { config.batman.origIntervalMs = lib.mkForce 500; };
      };
      read = skein: skein.profile.data;
      want = false;
    }
    {
      name = "a host replaces the data module by its key";
      module = {
        _file = ../../hosts/sim-node/default.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped;
      };
      want = false;
    }
    {
      name = "a test replaces the data module by its key";
      module = {
        _file = ./eval-profiles-readonly.nix;
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped;
      };
      want = true;
    }
  ];

  results = map (c: c // { got = evaluates c; }) cases;
  verdict = b: if b then "evaluates" else "fails evaluation";
  report = lib.concatMapStrings (
    r:
    "${
      if r.got == r.want then "ok  " else "FAIL"
    } ${r.name}: ${verdict r.got}, want ${verdict r.want}\n"
  ) results;
  failed = builtins.any (r: r.got != r.want) results;
in
pkgs.runCommand "eval-profiles-readonly"
  {
    inherit report;
    passAsFile = [ "report" ];
  }
  ''
    cat "$reportPath"
    ${lib.optionalString failed "exit 1"}
    touch $out
  ''
