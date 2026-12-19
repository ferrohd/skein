# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval tests for the build-time regulatory checks (S1.03; T8, T28). Every case in cases.nix runs
#   1. through the pure functions of nix/lib/regulatory.nix (exact set of failed check IDs), and
#   2. for etsi cases, through a full NixOS evaluation of the reference node with the case applied: valid cases
#      must evaluate, invalid ones must fail evaluation with exactly the expected [Ax] assertions
#      (or be rejected by the option types when the case says so).
{
  pkgs,
  lib,
  nixosConfiguration,
}:
let
  regulatory = import ../../lib/regulatory.nix { inherit lib; };
  cases = import ./cases.nix;
  shipped = nixosConfiguration.config.skein;
  radios = { inherit (shipped.radios.wifi) mesh24 mesh5; };

  profileOf = c: c.profile or "etsi";
  dataOf = c: lib.recursiveUpdate shipped.profiles.etsi (c.set or { });
  radiosOf = c: lib.recursiveUpdate radios (c.radios or { });

  try =
    x:
    let
      r = builtins.tryEval (builtins.deepSeq x x);
    in
    {
      ok = r.success;
      value = if r.success then r.value else null;
    };

  unit =
    c:
    try (
      regulatory.failedIds (
        regulatory.checkProfile (profileOf c) (dataOf c)
        ++ regulatory.checkRadioDefaults { ${profileOf c} = dataOf c; } (radiosOf c)
      )
    );

  # Messages of passing NixOS assertions may not evaluate, so only failed ones are read.
  skeinFailedIds =
    cfg:
    lib.sort lib.lessThan (
      lib.unique (
        lib.concatMap (
          a:
          let
            m = builtins.match "\\[(A[0-9]+)].*" a.message;
          in
          if m == null then [ ] else m
        ) (builtins.filter (a: !a.assertion) cfg.assertions)
      )
    );

  module =
    c:
    let
      inherit
        (nixosConfiguration.extendModules {
          modules = [
            {
              # Profile data is read-only (ADR-085 item 4): the case replaces the shipped data module.
              disabledModules = [ { key = "skein/profiles-data"; } ];
              skein.profiles.etsi = dataOf c;
              skein.radios.wifi = lib.mapAttrs (_: lib.mapAttrs (_: lib.mkForce)) (c.radios or { });
            }
          ];
        })
        config
        ;
    in
    {
      evaluates = (try config.system.build.toplevel.drvPath).ok;
      failed = try (skeinFailedIds config);
    };

  results = map (c: {
    inherit (c) name expect;
    profile = profileOf c;
    typeRejected = c.typeRejected or false;
    unit = unit c;
    module = if profileOf c == "etsi" then module c else null;
  }) cases;

  # Frequency maths against the MHz values written in 05 §3.2 and §3.4.
  helpers = [
    {
      name = "mesh24 channel 1 (05 §3.2)";
      got = regulatory.block24 1;
      want = {
        lo = 2402;
        hi = 2442;
      };
    }
    {
      name = "mesh5 100+104 (05 §3.2)";
      got = regulatory.block5 [
        100
        104
      ];
      want = {
        lo = 5490;
        hi = 5530;
      };
    }
    {
      name = "mesh5 108+112 (05 §3.2)";
      got = regulatory.block5 [
        108
        112
      ];
      want = {
        lo = 5530;
        hi = 5570;
      };
    }
    {
      name = "mesh5 132+136 (05 §3.2)";
      got = regulatory.block5 [
        132
        136
      ];
      want = {
        lo = 5650;
        hi = 5690;
      };
    }
    {
      name = "weather radar 116+120 (05 §3.4)";
      got = regulatory.block5 [
        116
        120
      ];
      want = {
        lo = 5570;
        hi = 5610;
      };
    }
    {
      name = "weather radar 124+128 (05 §3.4)";
      got = regulatory.block5 [
        124
        128
      ];
      want = {
        lo = 5610;
        hi = 5650;
      };
    }
  ];

  report = pkgs.writeText "regulatory-report.json" (builtins.toJSON { inherit results helpers; });
in
pkgs.runCommand "regulatory-checks" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  python3 ${./report.py} ${report}
  touch $out
''
