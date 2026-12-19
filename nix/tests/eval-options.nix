# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.20a, ADR-085): which settings of the skein module evaluate and which fail. Each case
# is a module added to the reference node; the whole system must evaluate (toplevel derivation) or
# fail evaluation. Later tasks add their cases to the table.
{
  pkgs,
  lib,
  nixosConfiguration,
}:
let
  evaluates =
    module:
    let
      inherit (nixosConfiguration.extendModules { modules = [ module ]; })
        config
        ;
    in
    (builtins.tryEval config.system.build.toplevel.drvPath).success;

  cases = [
    {
      name = "the reference node as it is";
      module = { };
      want = true;
    }
    {
      name = "a known settings key";
      module.skein.settings.node.id = 7;
      want = true;
    }
    {
      # The schema is closed (ADR-085 item 1), as node.toml's strict parser (ADR-076).
      name = "an unknown settings key";
      module.skein.settings.cot.formt = "xml";
      want = false;
    }
    {
      # No build-time mesh (ADR-076): [mesh] is node.toml only.
      name = "a node.toml section that defaults.toml does not have";
      module.skein.settings.mesh.name = "alpha";
      want = false;
    }
    {
      name = "a node ID outside 1-254";
      module.skein.settings.node.id = 255;
      want = false;
    }
    {
      name = "a profile that v1 does not ship";
      module.skein.settings.node.profile = "fcc";
      want = false;
    }
    {
      # Renamed to skein.settings.node.id (ADR-085 item 1); no shim.
      name = "the old option name node.idDefault";
      module.skein.node.idDefault = 7;
      want = false;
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
pkgs.runCommand "eval-options"
  {
    inherit report;
    passAsFile = [ "report" ];
  }
  ''
    cat "$reportPath"
    ${lib.optionalString failed "exit 1"}
    touch $out
  ''
