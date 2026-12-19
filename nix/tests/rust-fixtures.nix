# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (ADR-077): every fixture in nix/fixtures.nix equals, as data, the file Nix generates.
{
  pkgs,
  src,
  fixtures,
}:
let
  table = pkgs.writeText "fixtures.json" (
    builtins.toJSON (
      map (f: {
        inherit (f) path format;
        committed = "${src}/${f.path}";
        generated = "${f.generated}";
      }) fixtures
    )
  );
in
pkgs.runCommand "rust-fixtures" { nativeBuildInputs = [ pkgs.python3 ]; } ''
  python3 ${./rust-fixtures.py} ${table}
  touch $out
''
