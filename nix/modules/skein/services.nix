# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Service switches (07 §4). The systemd units are added by the tasks that implement each daemon.
{ lib, ... }:
let
  names = [
    "radiod"
    "linkd"
    "gossipd"
    "pttd"
    "videod"
    "cotd"
    "eudd"
    "dashboard"
    "umurmur"
    "mediamtx"
    "containers"
  ];
in
{
  options.skein.services = lib.genAttrs names (name: {
    enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Run ${name} on this node.";
    };
  });
}
