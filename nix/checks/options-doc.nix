# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The NixOS options reference (ADR-221 item 7), docs/reference/nixos-options.md: every visible `skein.*` option of
# nixosModules.skein and nixosModules.simhost (which brings the kernel's, batman-adv's and hwsim's), rendered by
# nixpkgs' nixosOptionsDoc, each declaration linked to its file from docs/reference/. A missing description fails the
# build (`warningsAreErrors`). checks.rust-fixtures keeps the committed file equal to this; `nix run .#update-fixtures`
# rewrites it.
{
  pkgs,
  lib,
  nixosSystem,
  skeinModule,
  simhostModule,
  flakeNixpkgs,
}:
let
  inherit
    (nixosSystem {
      modules = [
        flakeNixpkgs
        { nixpkgs.hostPlatform = "x86_64-linux"; }
        skeinModule
        simhostModule
      ];
    })
    options
    ;
  root = "${toString ../..}/";
  repositoryPath = declaration: lib.removePrefix root (toString declaration);
  doc = pkgs.nixosOptionsDoc {
    options = { inherit (options) skein; };
    transformOptions =
      option:
      option
      // {
        declarations = map (declaration: {
          name = repositoryPath declaration;
          url = "../../${repositoryPath declaration}";
        }) option.declarations;
      };
  };
  header = pkgs.writeText "header.md" ''
    # NixOS options (`skein.*`)

    Generated from the modules by `nix/checks/options-doc.nix` (ADR-221 item 7); `nix run .#update-fixtures` rewrites
    it and `checks.rust-fixtures` fails while it differs. Edit the options' declarations, not this file. What the options
    are for: 07 §4; the regulatory profile data: 05 §2.1.

  '';
in
pkgs.runCommand "nixos-options.md" { } ''
  cat ${header} ${doc.optionsCommonMark} > $out
''
