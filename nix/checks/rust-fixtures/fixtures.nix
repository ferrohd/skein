# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Files the Rust tests read, generated from the Nix side (ADR-076, ADR-077), so a schema or data
# change on either side fails CI instead of failing on a node, and the NixOS options reference
# (ADR-221 item 7). checks.rust-fixtures compares the committed copies with these; `nix run
# .#update-fixtures` rewrites them.
{
  pkgs,
  lib,
  nixosConfiguration,
  nixosSystem,
  skeinModule,
  simhostModule,
  flakeNixpkgs,
}:
let
  inherit (nixosConfiguration.config) environment;
  prettyJson =
    name: value:
    pkgs.runCommand name
      {
        nativeBuildInputs = [ pkgs.python3 ];
        json = builtins.toJSON value;
        passAsFile = [ "json" ];
      }
      ''
        python3 ${./pretty-json.py} "$jsonPath" > $out
      '';
  # The cases of the build-time checks on the radio defaults (A6, A16), replayed by the Rust
  # validator (T8).
  radioCases = map (c: { inherit (c) name radio expect; }) (
    builtins.filter (c: c ? radio) (import ../../tests/regulatory/cases.nix)
  );
  # The power fields of every profile, shipped (etsi) and L5 reference data (05 §6), for the tables
  # of the TX power formula.
  powerLimits = builtins.mapAttrs (
    _: p: builtins.mapAttrs (_: b: { inherit (b) maxEirpDbm maxConductedDbm; }) p.bands
  ) (nixosConfiguration.config.skein.profiles // import ../../lib/profiles-l5.nix);
in
[
  {
    # TimeoutStopSec and JobTimeoutSec of the wpa_supplicant@ units, which skein-systemd's test holds at
    # or below radiod's command bound (ADR-192 item 4, ADR-208).
    path = "crates/skein-systemd/tests/fixtures/wpa-supplicant-unit.json";
    format = "json";
    generated =
      let
        unit = nixosConfiguration.config.systemd.services."wpa_supplicant@";
      in
      prettyJson "wpa-supplicant-unit.json" {
        inherit (unit.serviceConfig) TimeoutStopSec;
        inherit (unit.unitConfig) JobTimeoutSec;
      };
  }
  {
    # Each band's wpa_supplicant unit as radios.nix names it, which radiod reads and starts (ADR-186
    # item 1, 03 §5): radiod's test holds its own names to these.
    path = "crates/skein-radiod/tests/fixtures/supplicant-units.json";
    format = "json";
    generated = prettyJson "supplicant-units.json" nixosConfiguration.config.skein.radios.supplicantUnits;
  }
  {
    path = "crates/skein-profiles/tests/fixtures/profiles.json";
    format = "json";
    generated = prettyJson "profiles.json" (
      builtins.fromJSON environment.etc."skein/profiles.json".text
    );
  }
  {
    path = "crates/skein-settings/tests/fixtures/defaults.toml";
    format = "toml";
    generated = environment.etc."skein/defaults.toml".source;
  }
  {
    path = "crates/skein-config/tests/fixtures/radio-cases.json";
    format = "json";
    generated = prettyJson "radio-cases.json" radioCases;
  }
  {
    path = "crates/skein-profiles/tests/fixtures/power-limits.json";
    format = "json";
    generated = prettyJson "power-limits.json" powerLimits;
  }
  {
    # Golden vectors of chan-seq-v1 from the independent Python reference (ADR-078).
    path = "crates/skein-config/tests/fixtures/chan-seq-v1.json";
    format = "json";
    generated = pkgs.runCommand "chan-seq-v1.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      python3 ${../../../tools/chan-seq-reference} > $out
    '';
  }
  {
    # Golden vectors of the node-ID suggestion node-id-v1 from the independent Python reference (ADR-079).
    path = "crates/skein-config/tests/fixtures/node-id-v1.json";
    format = "json";
    generated = pkgs.runCommand "node-id-v1.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      python3 ${../../../tools/node-id-reference} > $out
    '';
  }
  {
    # Golden vectors of the simulator's link budget and sim-rng-v1 from the independent Python
    # reference (ADR-101).
    path = "crates/skein-sim-model/tests/fixtures/link-budget-v1.json";
    format = "json";
    generated = pkgs.runCommand "link-budget-v1.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      python3 ${../../../tools/link-budget-reference} > $out
    '';
  }
  {
    # Golden vectors of the simulator's local frame from GeographicLib's CartConvert (ADR-103).
    path = "crates/skein-sim-model/tests/fixtures/local-frame-v1.json";
    format = "json";
    generated =
      pkgs.runCommand "local-frame-v1.json"
        {
          nativeBuildInputs = [
            pkgs.python3
            pkgs.geographiclib
          ];
        }
        ''
          python3 ${../../../tools/local-frame-reference} > $out
        '';
  }
  {
    # TXTIME of every PHY's rates from the independent Python reference of wmediumd's rate model
    # (ADR-112, ADR-087).
    path = "crates/skein-sim/tests/fixtures/wifi-txtime-v1.json";
    format = "json";
    generated = pkgs.runCommand "wifi-txtime-v1.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      python3 ${../../../tools/wifi-rates-reference} --txtime > $out
    '';
  }
  {
    # Protected mesh data frames from the independent Python reference of CCMP (ADR-113), which
    # checks itself against the standard's test vector.
    path = "crates/skein-sim/tests/fixtures/ccmp-v1.json";
    format = "json";
    generated =
      pkgs.runCommand "ccmp-v1.json"
        { nativeBuildInputs = [ (pkgs.python3.withPackages (ps: [ ps.cryptography ])) ]; }
        ''
          python3 ${../../../tools/ccmp-reference} > $out
        '';
  }
  {
    # Golden vectors of random waypoint and random placement from the independent Python reference
    # (ADR-104).
    path = "crates/skein-sim-model/tests/fixtures/mobility-v1.json";
    format = "json";
    generated = pkgs.runCommand "mobility-v1.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      python3 ${../../../tools/mobility-reference} > $out
    '';
  }
  {
    # The options reference docs/plan/07-software.md §4 points to (ADR-221 item 7).
    path = "docs/reference/nixos-options.md";
    format = "text";
    generated = import ../options-doc.nix {
      inherit
        pkgs
        lib
        nixosSystem
        skeinModule
        simhostModule
        flakeNixpkgs
        ;
    };
  }
]
