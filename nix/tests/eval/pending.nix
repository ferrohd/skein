# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.21, ADR-085 item 5), a nix-unit suite (ADR-221 item 4): options declared before their implementation
# warn when set.
# - The reference node and every host evaluate without any warning.
# - Each row of nix/lib/pending.nix, set to a test value, gives exactly one warning, naming the option
#   and the task that implements it; set to its default, none.
# - Every row has a test value here and every test value a row, so removing a row (its task is done)
#   also removes its test value.
{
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
    expr = warnings;
    expected = [ ];
  };

  rowCases = lib.concatMap (
    row:
    let
      name = lib.showOption row.option;
      value = testValues.${name};
      inherit ((lib.getAttrFromPath row.option referenceNode.options)) default;
    in
    [
      {
        name = "${name} = ${builtins.toJSON value} warns, naming ${row.task}";
        expr = warningsWith (lib.setAttrByPath row.option value);
        expected = [
          "${name} = ${builtins.toJSON value} has no effect yet: ${row.task} implements it (ADR-085)."
        ];
      }
      (noWarnings "${name} at its default does not warn" (
        warningsWith (lib.setAttrByPath row.option default)
      ))
    ]
  ) (builtins.filter (row: testValues ? ${lib.showOption row.option}) pending.table);
in
import ./lib/suite.nix { inherit lib; } (
  [
    {
      name = "every row has a test value and every test value a row";
      expr = lib.sort lib.lessThan rowNames;
      expected = lib.sort lib.lessThan (builtins.attrNames testValues);
    }
    (noWarnings "the reference node evaluates without warnings" referenceNode.config.warnings)
  ]
  ++ lib.mapAttrsToList (
    name: host: noWarnings "host ${name} evaluates without warnings" host.config.warnings
  ) hosts
  ++ rowCases
)
