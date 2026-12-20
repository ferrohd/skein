# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Radio options (07 §4): the Wi-Fi card, Skein's wpa_supplicant, and the build-time checks on the
# per-band node settings (skein.settings.radio, settings.nix). Channels are not configurable per node
# (mesh24 fixed, mesh5 from the mesh ID hash, 04/05).
{
  config,
  lib,
  skeinPkgs,
  ...
}:
let
  inherit (lib) mkOption types;
  cfg = config.skein;
  regulatory = import ../../lib/regulatory.nix { inherit lib; };
in
{
  options.skein.radios.wifi.card = mkOption {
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

  # The wpa_supplicant of both meshes: 2.12.2 with the patches of 04 §4.2 (ADR-084). Its first user
  # is the sim platform's static mesh (ADR-100); skein-radiod runs it on every platform (S3.04).
  options.skein.wpaSupplicant.package = lib.mkPackageOption skeinPkgs "wpa-supplicant" {
    pkgsText = "skeinPkgs";
  };

  # A6 and A16 at build time (ADR-072, ADR-080): the per-band settings written to
  # /etc/skein/defaults.toml, A16 against every shipped profile.
  config.assertions = lib.mkIf cfg.enable (
    map (r: {
      assertion = r.ok;
      message = "[${r.id}] ${r.message}";
    }) (regulatory.checkRadioDefaults cfg.profiles cfg.settings.radio)
  );
}
