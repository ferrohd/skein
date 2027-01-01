# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# `nix run .#update-fixtures` from the repository root rewrites the Rust test fixtures that are
# generated from Nix (nix/checks/rust-fixtures/fixtures.nix, ADR-077). x86_64 only: the fixtures come
# from the x86_64 reference node (nix/tests/reference-node.nix).
{ lib, referenceNode, ... }:
{
  perSystem =
    { pkgs, system, ... }:
    {
      apps = lib.optionalAttrs (system == "x86_64-linux") {
        update-fixtures =
          let
            fixtures = import ../checks/rust-fixtures/fixtures.nix {
              inherit pkgs;
              nixosConfiguration = referenceNode;
            };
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
            meta.description = "Rewrite the Rust test fixtures generated from Nix";
          };
      };
    };
}
