# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Options declared ahead of their implementation (07 §4; ADR-085 item 5 as amended by ADR-086). Set
# to anything but their default, they would silently do nothing, so each gives a build warning that
# names the task implementing it. The implementing task removes its row (AGENTS.md); the eval test
# eval-pending holds a test value for every row.
{ lib }:
let
  # Each option declared ahead of its implementation, by its name, and the task that implements it: the table of
  # ADR-085 item 5.
  rows = {
    "skein.radios.wifi.card" = "S3.03";
    "skein.batman.origIntervalMs" = "S3.07";
    "skein.batman.elpIntervalMs.mesh24" = "S3.07";
    "skein.batman.elpIntervalMs.mesh5" = "S3.07";
    "skein.batman.fastRepair" = "S5.03";
    "skein.gossip.hmac" = "S4.03";
    "skein.gateway.uplink.interface" = "S6.02";
    "skein.gateway.health.intervalS" = "S6.04";
    "skein.gateway.health.failures" = "S6.04";
    "skein.gateway.health.successes" = "S6.04";
    "skein.cot.tcpPort" = "A1.04";
  };
  table = lib.mapAttrsToList (name: task: {
    option = lib.splitString "." name;
    inherit task;
  }) rows;
in
{
  inherit table;

  # The warnings for a configuration: one per row whose value differs from the option's default.
  # Reading every value also type-checks options that nothing else reads yet.
  warnings =
    options: config:
    lib.concatMap (
      row:
      let
        value = lib.getAttrFromPath row.option config;
        inherit (lib.getAttrFromPath row.option options) default;
      in
      lib.optional (value != default)
        "${lib.showOption row.option} = ${builtins.toJSON value} has no effect yet: ${row.task} implements it (ADR-085)."
    ) table;
}
