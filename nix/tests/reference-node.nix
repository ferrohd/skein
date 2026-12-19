# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Reference node (ADR-085 item 8): the skein module with its defaults, evaluated by the eval tests
# and for the Rust fixtures instead of a host, so a host's settings (hosts/*) cannot move what those
# tests expect. It sets only what an evaluation needs, and keeps the platform modules out, so it stays
# the skein module's defaults.
{
  disabledModules = [ { key = "skein/platforms"; } ];
  skein = {
    enable = true;
    # A required option; sim needs no hardware (its platform module is disabled above).
    platform = "sim";
  };
  # No bootloader or kernel to choose: nothing here boots.
  boot.isContainer = true;
  nixpkgs.hostPlatform = "x86_64-linux";
  networking.hostName = "skein-reference";
  system.stateVersion = "26.11";
}
