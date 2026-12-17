# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Media options (07 §4): video HQ mode and NATO 6-pin accessory power. Packages and services
# (GStreamer, MediaMTX, umurmur, USB gadget) arrive with the A-phases.
{ lib, ... }:
let
  inherit (lib) mkOption types;
in
{
  options.skein = {
    video.highMode = mkOption {
      type = types.enum [
        "1080p30"
        "720p60"
      ];
      default = "1080p30";
      description = "HQ rendition per source, both 3 Mb/s; LQ is fixed (ADR-064).";
    };
    audio.accessoryPower = mkOption {
      type = types.bool;
      default = false;
      description = "3.3 V accessory power on the NATO 6-pin connector (ADR-066), off by default (ADR-070 D4).";
    };
  };
}
