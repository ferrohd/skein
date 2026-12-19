# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval tests for the build-time regulatory checks (S1.03; T8, T28). Every case in cases.nix runs
#   1. through the pure functions of nix/lib/regulatory.nix (exact set of failed check IDs), and
#   2. for etsi cases, through a full NixOS evaluation of sim-node with the case applied: valid cases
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
              skein.profiles.etsi = lib.mkForce (dataOf c);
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
  python3 - ${report} <<'PY'
  import json, sys

  report = json.load(open(sys.argv[1]))
  failures = 0

  def verdict(c):
      want = sorted(c["expect"])
      problems = []
      u = c["unit"]
      if not u["ok"]:
          problems.append("unit: evaluation error")
      elif sorted(u["value"]) != want:
          problems.append(f"unit: failed {sorted(u['value'])}, want {want}")
      m = c["module"]
      if m is not None:
          f = m["failed"]
          if not want:
              if not m["evaluates"]:
                  problems.append("module: valid case does not evaluate")
              if not f["ok"] or f["value"] != []:
                  problems.append(f"module: unexpected assertions {f['value']}")
          elif c["typeRejected"]:
              if m["evaluates"] or f["ok"]:
                  problems.append("module: expected the option types to reject the value")
          else:
              if m["evaluates"]:
                  problems.append("module: invalid case evaluates")
              if not f["ok"]:
                  problems.append("module: assertions do not evaluate (type error?)")
              elif sorted(f["value"]) != want:
                  problems.append(f"module: failed {sorted(f['value'])}, want {want}")
      return problems

  width = max(len(c["name"]) for c in report["results"])
  for c in report["results"]:
      problems = verdict(c)
      layer = "unit" if c["module"] is None else ("unit+types" if c["typeRejected"] else "unit+module")
      status = "FAIL" if problems else "ok"
      print(f"{status:4} {c['name']:{width}}  {layer:11} expect {sorted(c['expect']) or 'valid'}")
      for p in problems:
          print(f"       {p}")
      failures += bool(problems)

  for h in report["helpers"]:
      ok = h["got"] == h["want"]
      print(f"{'ok' if ok else 'FAIL':4} {h['name']}: {h['got']['lo']}–{h['got']['hi']} MHz")
      failures += not ok

  print(f"{len(report['results'])} cases, {len(report['helpers'])} frequency vectors, {failures} failures")
  sys.exit(1 if failures else 0)
  PY
  touch $out
''
