# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (S1.10, ADR-084): every patch of patches.nix comes from its recorded source. The sources are
# fetched at their pinned commits (fixed-output, so their hashes are checked); a verbatim patch must
# be identical to its source; patches/ holds exactly the listed files.
{
  lib,
  runCommand,
  fetchurl,
  patchutils,
}:
let
  manifest = import ./patches.nix;
  # The diff of a patch file without its message, footer and index lines.
  diffOnly = file: "filterdiff --clean ${file} | grep -v '^index '";
  fetchSource =
    { file, source, ... }:
    if source.generated or false then
      fetchurl {
        name = file;
        inherit (source) url hash;
        nativeBuildInputs = [ patchutils ];
        postFetch = ''
          ${diffOnly ''"$out"''} > "$TMPDIR/diff"
          mv "$TMPDIR/diff" "$out"
        '';
      }
    else
      fetchurl {
        name = file;
        inherit (source) url hash;
      };
  entries = map (p: {
    inherit (p) file status;
    generated = p.source.generated or false;
    vendored = ./patches + "/${p.file}";
    source = fetchSource p;
  }) manifest.patches;
  listed = lib.sort lib.lessThan (map (p: p.file) manifest.patches);
  present = lib.sort lib.lessThan (builtins.attrNames (builtins.readDir ./patches));
in
assert lib.assertMsg (listed == present)
  "nix/pkgs/wpa-supplicant: patches/ (${toString present}) differs from patches.nix (${toString listed})";
runCommand "wpa-supplicant-patches" { nativeBuildInputs = [ patchutils ]; } (
  lib.concatMapStrings (
    e:
    {
      verbatim =
        if e.generated then
          ''
            ${diffOnly e.vendored} | cmp - ${e.source} || { echo "FAIL ${e.file}: diff differs from its source"; exit 1; }
            echo "ok    ${e.file}: same diff as its source"
          ''
        else
          ''
            cmp ${e.vendored} ${e.source} || { echo "FAIL ${e.file}: differs from its source"; exit 1; }
            echo "ok    ${e.file}: identical to its source"
          '';
      rebased = ''
        echo "ok    ${e.file}: rebased; source present with the recorded hash"
      '';
    }
    .${e.status} or (throw "nix/pkgs/wpa-supplicant: ${e.file} has unknown status ${e.status}")
  ) entries
  + ''
    touch $out
  ''
)
