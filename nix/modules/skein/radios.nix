# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Radio options (07 §4): Wi-Fi card and the two mesh bands. Channels are not configurable per node
# (mesh24 fixed, mesh5 from the mesh ID hash, 04/05).
{ config, lib, ... }:
let
  inherit (lib) mkOption types;
  regulatory = import ../../lib/regulatory.nix { inherit lib; };
  band = name: {
    enable = mkOption {
      type = types.bool;
      default = true;
      description = "Enable the ${name} mesh interface.";
    };
    antennaGainDbi = mkOption {
      type = types.float;
      default = 5.0;
      description = "Antenna gain in dBi (≥ 0; bundled antennas, 07 §4).";
    };
    feedLossDb = mkOption {
      type = types.float;
      default = 0.0;
      description = "Feed-line loss in dB (≥ 0; values above 3 dB count as 3 dB, ADR-060).";
    };
  };
in
{
  options.skein.radios.wifi = {
    card = mkOption {
      type = types.enum [
        "aw7916-npd"
        "aw7916-aed"
        "aw7990-npd"
        "aw7990-aed"
        "wle7002e25"
      ];
      default = "aw7916-npd";
      description = "Wi-Fi card; selects the driver quirk module. aw7916-npd is the provisional reference until WPR.1 (ADR-061).";
    };
    mesh24 = band "2.4 GHz (mesh24)";
    mesh5 = band "5 GHz DFS (mesh5)";
  };

  # A6 and A16 at build time (ADR-072, ADR-080): the per-band defaults written to
  # /etc/skein/defaults.toml, A16 against every shipped profile.
  config.assertions = lib.mkIf config.skein.enable (
    map (r: {
      assertion = r.ok;
      message = "[${r.id}] ${r.message}";
    }) (regulatory.checkRadioDefaults config.skein.profiles config.skein.radios.wifi)
  );
}
