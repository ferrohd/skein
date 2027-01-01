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
  # radiod's command bound, skein_systemd::COMMAND_BOUND (ADR-192 item 2, ADR-208), in whole
  # milliseconds as skein-systemd's test reads it (nix/checks/rust-fixtures/fixtures.nix): the
  # units' timeouts stay at or below it (ADR-192 item 4), so what radiod stopped waiting for ends.
  commandBound = "200ms";
  # The template of the bands' wpa_supplicant units (ADR-186 item 1, 03 §5), one instance per band.
  supplicantTemplate = "wpa_supplicant@";
  # skein-common's bands, by their text forms, which name their interfaces and their units' instances;
  # one list for every Nix file is #939.
  bands = [
    "mesh24"
    "mesh5"
  ];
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

  options.skein.radios.supplicantUnits = mkOption {
    type = types.attrsOf types.str;
    internal = true;
    readOnly = true;
    default = lib.genAttrs bands (band: "${supplicantTemplate}${band}.service");
    description = "Each band's wpa_supplicant unit, the template's instance named by the band: the units radiod reads and starts; its test reads them (nix/checks/rust-fixtures/fixtures.nix).";
  };

  # The wpa_supplicant of both meshes: 2.12.2 with the patches of 04 §4.2 (ADR-084). Its first user
  # is the sim platform's static mesh (ADR-100); skein-radiod runs it on every platform (S3.04).
  options.skein.wpaSupplicant.package = lib.mkPackageOption skeinPkgs "wpa-supplicant" {
    pkgsText = "skeinPkgs";
  };

  # Read-only, so the template and what reads it name one directory: the wpa-supplicant VM test, and
  # radiod's unit, whose RuntimeDirectory S3.04 derives from it (its path under /run).
  options.skein.wpaSupplicant.configDirectory = mkOption {
    type = types.strMatching "/.+";
    default = "/run/skein/radiod";
    readOnly = true;
    internal = true;
    description = "Where skein-radiod writes each band's wpa_supplicant configuration and its wpa_supplicant@ unit reads it: radiod's runtime directory, which radiod's unit declares and its restarts keep (ADR-209 item 1).";
  };

  config = lib.mkIf cfg.enable {
    # A6 and A16 at build time (ADR-072, ADR-080): the per-band settings written to
    # /etc/skein/defaults.toml, A16 against every shipped profile.
    assertions = map (r: {
      assertion = r.ok;
      message = "[${r.id}] ${r.message}";
    }) (regulatory.checkRadioDefaults cfg.profiles cfg.settings.radio);

    # One wpa_supplicant per band, wpa_supplicant@mesh24 and @mesh5 (ADR-186 item 1, 03 §5): skein-radiod
    # writes the band's configuration (04 §4.1) into configDirectory while the unit is stopped, then starts or
    # stops the unit over D-Bus through skein-systemd and waits for its job (S3.04). No target wants it.
    # The interface is radiod's, created before the start (ADR-196), so the unit has no device dependency
    # on it (ADR-192 item 4). %I is the instance unescaped, the band's interface name.
    systemd.services.${supplicantTemplate} = {
      description = "wpa_supplicant of the Skein mesh band %I";
      serviceConfig = {
        ExecStart = "${lib.getExe' cfg.wpaSupplicant.package "wpa_supplicant"} -D nl80211 -i %I -c ${cfg.wpaSupplicant.configDirectory}/wpa_supplicant-%I.conf";
        Restart = "on-failure";
        # The control sockets' directory, ctrl_interface=/run/wpa_supplicant (04 §4.1), which both bands
        # share: kept when either stops, as systemd would otherwise remove it under the other, whose
        # wpa_supplicant removes its own socket (ADR-209).
        RuntimeDirectory = "wpa_supplicant";
        RuntimeDirectoryPreserve = "yes";
        # A stop radiod stopped waiting for ends: what has not exited by then is killed.
        TimeoutStopSec = commandBound;
      };
      # A job radiod stopped waiting for is cancelled.
      unitConfig.JobTimeoutSec = commandBound;
    };
  };
}
