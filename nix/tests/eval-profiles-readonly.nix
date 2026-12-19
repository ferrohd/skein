# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.19, ADR-085 item 4): profile data is read-only. A module that defines any field of
# skein.profiles fails evaluation, lib.mkForce included and even with the shipped value; replacing
# the keyed data module, as the regulatory tests do, evaluates.
{
  pkgs,
  lib,
  nixosConfiguration,
}:
let
  shipped = nixosConfiguration.config.skein.profiles.etsi;
  evaluates =
    module:
    let
      profiles = (nixosConfiguration.extendModules { modules = [ module ]; }).config.skein.profiles;
    in
    (builtins.tryEval (builtins.deepSeq profiles true)).success;

  cases = [
    {
      name = "the shipped data alone";
      module = { };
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
      name = "a test replaces the data module by its key";
      module = {
        disabledModules = [ { key = "skein/profiles-data"; } ];
        skein.profiles.etsi = shipped;
      };
      want = true;
    }
  ];

  results = map (c: c // { got = evaluates c.module; }) cases;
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
