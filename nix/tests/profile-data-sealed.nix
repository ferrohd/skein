# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (S1.19, ADR-085 item 4): the key of the shipped profile data module appears only where it is
# defined (nix/modules/skein/profiles.nix) and in the tests (nix/tests/). Disabling the module by
# its key is the only way to replace read-only profile data, so no host or module may use it. The
# seal in profiles.nix applies the same policy at evaluation to the files that define skein.profiles,
# so a key built from parts is refused too (ADR-122). Reads the Nix files only, so other changes do
# not rerun it.
{ pkgs, lib }:
let
  root = ../..;
  nixFiles = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.fileFilter (file: file.hasExt "nix") root;
  };
in
pkgs.runCommand "profile-data-sealed" { } ''
  cd ${nixFiles}
  found=$(grep -rlF 'skein/profiles-data' --include='*.nix' . \
    | grep -v -e '^\./nix/tests/' -e '^\./nix/modules/skein/profiles\.nix$' || true)
  if [ -n "$found" ]; then
    echo "The profile data key skein/profiles-data is used outside nix/tests/ (ADR-085 item 4):" >&2
    echo "$found" >&2
    exit 1
  fi
  echo "skein/profiles-data: only in nix/modules/skein/profiles.nix and nix/tests/"
  touch $out
''
