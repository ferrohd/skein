# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# `nix run .#update-fixtures` from the repository root rewrites the files generated from Nix: the
# Rust test fixtures and the NixOS options reference (nix/checks/rust-fixtures/fixtures.nix,
# ADR-077, ADR-221). x86_64 only: the fixtures come from the x86_64 reference node
# (nix/tests/reference-node.nix).
{ lib, ... }:
{
  perSystem =
    {
      pkgs,
      callTest,
      system,
      ...
    }:
    {
      apps = lib.optionalAttrs (system == "x86_64-linux") {
        update-fixtures =
          let
            fixtures = callTest ../checks/rust-fixtures/fixtures.nix { };
            script = pkgs.writeShellApplication {
              name = "update-fixtures";
              text = ''
                if [ ! -f flake.nix ] || [ ! -d crates/skein-common ]; then
                  echo "update-fixtures: run from the repository root" >&2
                  exit 1
                fi
              ''
              + lib.concatMapStrings (f: ''
                install -m 0644 ${f.generated} ${f.path}
                echo "updated ${f.path}"
              '') fixtures;
            };
          in
          {
            program = "${script}/bin/update-fixtures";
            meta.description = "Rewrite the files generated from Nix: the Rust test fixtures and the NixOS options reference";
          };
      };
    };
}
