# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Service switches (07 §4). The systemd units are added by the tasks that implement each daemon,
# named in each description. No warning while a unit is missing: disabling a service that does not
# run yet already does what it says (ADR-085 item 5).
{ lib, ... }:
let
  # The task that adds each unit (12 §5).
  tasks = {
    radiod = "S3.01m";
    linkd = "S4.07";
    gossipd = "S4.02";
    pttd = "A2.01";
    videod = "A3.01";
    cotd = "A1.01";
    eudd = "A4.01";
    dashboard = "S7.01";
    umurmur = "A2.07";
    mediamtx = "A3.03";
    containers = "A5.01";
  };
in
{
  options.skein.services = lib.mapAttrs (name: task: {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Run ${name} on this node. Its unit arrives with ${task}; until then nothing runs.";
    };
  }) tasks;
}
