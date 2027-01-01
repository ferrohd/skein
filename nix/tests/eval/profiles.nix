# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Eval test (S1.02): profile data matches the tables of 05 §3 (etsi) and 05 §6 (L5 reference),
# restated here independently of profiles.nix.
{ pkgs, nixosConfiguration }:
let
  inherit (nixosConfiguration.config) skein;
  data = pkgs.writeText "profiles.json" (
    builtins.toJSON {
      selected = skein.profile.data;
      etsi = skein.profiles.etsi;
      # The timers alone: the option set also holds the module's packages (ADR-221 item 1).
      batmanOption = { inherit (skein.batman) origIntervalMs elpIntervalMs; };
      l5 = import ../../lib/profiles-l5.nix;
    }
  );
in
pkgs.runCommand "eval-profiles" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  python3 ${./profiles.py} ${data}
  touch $out
''
