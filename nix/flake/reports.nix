# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Reports (ADR-221 item 2): outputs that measure and never fail, so they are no checks, as
# `legacyPackages.<system>.reports`. No job builds them; CI evaluates them (ci.nix, `flake-outputs`).
# x86_64-linux only, as the hosts they read.
#   nix build .#reports.sim-node-closure && cat result
{ self, lib, ... }:
{
  perSystem =
    { pkgs, system, ... }:
    {
      legacyPackages.reports = lib.optionalAttrs (system == "x86_64-linux") {
        # S1.12: the sim-node system's closure, the baseline S2.15 trims against.
        sim-node-closure = import ../reports/sim-node-closure.nix {
          inherit pkgs;
          nixosConfiguration = self.nixosConfigurations.sim-node;
        };
      };
    };
}
