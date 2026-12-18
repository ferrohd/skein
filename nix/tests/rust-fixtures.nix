# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (ADR-077): every fixture in nix/fixtures.nix equals, as data, the file Nix generates.
{
  pkgs,
  lib,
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
  python3 - ${table} <<'PY'
  import json, sys, tomllib

  def load(path, fmt):
      with open(path, "rb") as f:
          return json.load(f) if fmt == "json" else tomllib.load(f)

  stale = []
  for f in json.load(open(sys.argv[1])):
      if load(f["committed"], f["format"]) == load(f["generated"], f["format"]):
          print(f"ok   {f['path']}")
      else:
          print(f"FAIL {f['path']} differs from what Nix generates")
          stale.append(f["path"])
  if stale:
      print("Regenerate with: nix run .#update-fixtures (from the repository root), then commit.")
      sys.exit(1)
  PY
  touch $out
''
