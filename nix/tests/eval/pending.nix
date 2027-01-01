# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.21, ADR-085 item 5): options declared before their implementation warn when set.
# - The reference node and every host evaluate without any warning.
# - Each row of nix/lib/pending.nix, set to a test value, gives exactly one warning, naming the option
#   and the task that implements it; set to its default, none.
# - Every row has a test value here and every test value a row, so removing a row (its task is done)
#   also removes its test value.
{
  pkgs,
  lib,
  referenceNode,
  hosts,
}:
let
  pending = import ../../lib/pending.nix { inherit lib; };

  # Values other than the defaults, for this test only.
  testValues = {
    "skein.radios.wifi.card" = "aw7990-npd";
    "skein.batman.origIntervalMs" = 500;
    "skein.batman.elpIntervalMs.mesh24" = 500;
    "skein.batman.elpIntervalMs.mesh5" = 500;
    "skein.batman.fastRepair" = false;
    "skein.gossip.hmac" = false;
    "skein.gateway.uplink.interface" = "wan0";
    "skein.gateway.health.intervalS" = 10;
    "skein.gateway.health.failures" = 5;
    "skein.gateway.health.successes" = 5;
    "skein.cot.tcpPort" = 8088;
  };

  rowNames = map (row: lib.showOption row.option) pending.table;
  warningsWith = module: (referenceNode.extendModules { modules = [ module ]; }).config.warnings;
  noWarnings = name: warnings: {
    inherit name;
    ok = warnings == [ ];
    detail = toString warnings;
  };

  rowCases = lib.concatMap (
    row:
    let
      name = lib.showOption row.option;
      value = testValues.${name};
      set = warningsWith (lib.setAttrByPath row.option value);
      inherit ((lib.getAttrFromPath row.option referenceNode.options)) default;
    in
    [
      {
        name = "${name} = ${builtins.toJSON value} warns, naming ${row.task}";
        ok =
          builtins.length set == 1
          && lib.hasInfix name (builtins.head set)
          && lib.hasInfix row.task (builtins.head set);
        detail = toString set;
      }
      (noWarnings "${name} at its default does not warn" (
        warningsWith (lib.setAttrByPath row.option default)
      ))
    ]
  ) (builtins.filter (row: testValues ? ${lib.showOption row.option}) pending.table);

  results = [
    {
      name = "every row has a test value and every test value a row";
      ok = lib.sort lib.lessThan rowNames == lib.sort lib.lessThan (builtins.attrNames testValues);
      detail = "rows: ${toString rowNames}; test values: ${toString (builtins.attrNames testValues)}";
    }
    (noWarnings "the reference node evaluates without warnings" referenceNode.config.warnings)
  ]
  ++ lib.mapAttrsToList (
    name: host: noWarnings "host ${name} evaluates without warnings" host.config.warnings
  ) hosts
  ++ rowCases;

  report = lib.concatMapStrings (
    r: if r.ok then "ok   ${r.name}\n" else "FAIL ${r.name}: ${r.detail}\n"
  ) results;
  failed = builtins.any (r: !r.ok) results;
in
pkgs.runCommand "eval-pending"
  {
    inherit report;
    passAsFile = [ "report" ];
  }
  ''
    cat "$reportPath"
    ${lib.optionalString failed "exit 1"}
    touch $out
  ''
