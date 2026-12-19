# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Options declared ahead of their implementation (07 §4; ADR-085 item 5 as amended by ADR-086). Set
# to anything but their default, they would silently do nothing, so each gives a build warning that
# names the task implementing it. The implementing task removes its row (AGENTS.md); the eval test
# eval-pending holds a test value for every row.
{ lib }:
let
  table = [
    {
      option = [
        "skein"
        "radios"
        "wifi"
        "card"
      ];
      task = "S3.03";
    }
    {
      option = [
        "skein"
        "batman"
        "origIntervalMs"
      ];
      task = "S3.07";
    }
    {
      option = [
        "skein"
        "batman"
        "elpIntervalMs"
        "mesh24"
      ];
      task = "S3.07";
    }
    {
      option = [
        "skein"
        "batman"
        "elpIntervalMs"
        "mesh5"
      ];
      task = "S3.07";
    }
    {
      option = [
        "skein"
        "batman"
        "fastRepair"
      ];
      task = "S5.03";
    }
    {
      option = [
        "skein"
        "gossip"
        "hmac"
      ];
      task = "S4.03";
    }
    {
      option = [
        "skein"
        "gateway"
        "uplink"
        "interface"
      ];
      task = "S6.02";
    }
    {
      option = [
        "skein"
        "gateway"
        "health"
        "intervalS"
      ];
      task = "S6.04";
    }
    {
      option = [
        "skein"
        "gateway"
        "health"
        "failures"
      ];
      task = "S6.04";
    }
    {
      option = [
        "skein"
        "gateway"
        "health"
        "successes"
      ];
      task = "S6.04";
    }
    {
      option = [
        "skein"
        "cot"
        "tcpPort"
      ];
      task = "A1.04";
    }
  ];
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
