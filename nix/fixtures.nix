# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Files the Rust tests read, generated from the Nix side (ADR-076, ADR-077), so a schema or data
# change on either side fails CI instead of failing on a node. checks.rust-fixtures compares the
# committed copies with these; `nix run .#update-fixtures` rewrites them.
{ pkgs, nixosConfiguration }:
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
        python3 -c 'import json, sys; print(json.dumps(json.load(open(sys.argv[1])), indent=2, sort_keys=True))' \
          "$jsonPath" > $out
      '';
  # The A6 cases of the build-time checks, replayed by the Rust validator (T8).
  a6Cases = map (c: { inherit (c) name radios expect; }) (
    builtins.filter (c: c ? radios) (import ./tests/regulatory/cases.nix)
  );
in
[
  {
    path = "crates/skein-common/tests/fixtures/profiles.json";
    format = "json";
    generated = prettyJson "profiles.json" (
      builtins.fromJSON environment.etc."skein/profiles.json".text
    );
  }
  {
    path = "crates/skein-common/tests/fixtures/defaults.toml";
    format = "toml";
    generated = environment.etc."skein/defaults.toml".source;
  }
  {
    path = "crates/skein-common/tests/fixtures/a6-cases.json";
    format = "json";
    generated = prettyJson "a6-cases.json" a6Cases;
  }
  {
    # Golden vectors of chan-seq-v1 from the independent Python reference (ADR-078).
    path = "crates/skein-common/tests/fixtures/chan-seq-v1.json";
    format = "json";
    generated = pkgs.runCommand "chan-seq-v1.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      python3 ${../tools/chan-seq-reference} > $out
    '';
  }
  {
    # Golden vectors of the node-ID suggestion node-id-v1 from the independent Python reference (ADR-079).
    path = "crates/skein-common/tests/fixtures/node-id-v1.json";
    format = "json";
    generated = pkgs.runCommand "node-id-v1.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
      python3 ${../tools/node-id-reference} > $out
    '';
  }
]
