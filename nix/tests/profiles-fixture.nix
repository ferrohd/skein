# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (S1.04a, ADR-076): the profiles.json fixture parsed by the Rust tests
# (crates/skein-common/tests/fixtures/profiles.json) equals the file Nix writes for sim-node, so a
# schema change on either side fails CI instead of failing on a node.
{ pkgs, nixosConfiguration }:
let
  generated =
    pkgs.writeText "profiles.json"
      nixosConfiguration.config.environment.etc."skein/profiles.json".text;
in
pkgs.runCommand "profiles-fixture" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  python3 - ${generated} ${../../crates/skein-common/tests/fixtures/profiles.json} <<'PY'
  import json, sys
  generated, fixture = (json.load(open(p)) for p in sys.argv[1:])
  if generated != fixture:
      print("crates/skein-common/tests/fixtures/profiles.json is out of date. Regenerate it with:")
      print("  nix eval --raw '.#nixosConfigurations.sim-node.config.environment.etc.\"skein/profiles.json\".text' \\")
      print("    | python3 -c 'import json,sys; print(json.dumps(json.load(sys.stdin), indent=2, sort_keys=True))' \\")
      print("    > crates/skein-common/tests/fixtures/profiles.json")
      sys.exit(1)
  print("profiles.json fixture matches the Nix output")
  PY
  touch $out
''
