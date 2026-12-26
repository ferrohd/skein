# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The reference node (nix/tests/reference-node.nix, ADR-085 item 8) as the `referenceNode` argument
# of the other flake modules: the eval tests and the Rust fixtures read it. Not a flake output.
{
  self,
  inputs,
  flakeNixpkgs,
  ...
}:
{
  _module.args.referenceNode = inputs.nixpkgs.lib.nixosSystem {
    modules = [
      self.nixosModules.skein
      ../tests/reference-node.nix
      flakeNixpkgs
    ];
  };
}
