# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Experiments (08 §4): VM tests that are no checks, too long for `nix flake check`, as
# `legacyPackages.<system>.experiments`. No job builds them; CI evaluates them (ci.nix,
# `flake-outputs`), so a change that breaks one fails CI. Run one by its driver, which keeps its
# output whatever the result, in a fresh XDG_RUNTIME_DIR: the driver passes files out through
# $XDG_RUNTIME_DIR/shared-xchg ($TMPDIR/shared-xchg only where XDG_RUNTIME_DIR is unset) and keeps
# it between runs, so a later run nests its output in an earlier run's, which then reads as its
# own (#563):
#   nix build .#experiments.sim-reboot.driver -o sim-reboot && XDG_RUNTIME_DIR=$(mktemp -d) sim-reboot/bin/nixos-test-driver -o DIR
# or with other arguments, e.g. one cycle:
#   nix build --impure -o sim-reboot --expr '((builtins.getFlake (toString ./.)).legacyPackages.x86_64-linux.experiments.sim-reboot.override { cycles = [ "lost-close" ]; }).driver'
{ self, lib, ... }:
{
  perSystem =
    { pkgs, skeinPkgs, ... }:
    {
      legacyPackages.experiments = {
        # #278: node 4's neighbours peer with its new instance again after a reboot, a crash or a
        # lost CLOSE, each cycle's outcome recorded with the static mesh's debug log. It becomes a
        # check with #278's fix and a reproducer of the path that fails.
        sim-reboot = lib.makeOverridable (import ../tests/vm/sim-reboot.nix) {
          inherit pkgs;
          skeinSim = skeinPkgs.rust.packages.skein-sim;
          simhostModule = self.nixosModules.simhost;
          nodeSystem =
            (self.nixosConfigurations.sim-node.extendModules {
              modules = [ { skein.staticMesh.debug = true; } ];
            }).config.system.build.toplevel;
          check = false;
        };
        # #408: a dead link backs up wmediumd's medium; each run's files, hwsim's counters and a summary,
        # for the fix to be judged by.
        medium-backlog = import ../tests/vm/medium-backlog.nix {
          inherit pkgs;
          skeinSim = skeinPkgs.rust.packages.skein-sim;
          simhostModule = self.nixosModules.simhost;
          nodeSystem = self.nixosConfigurations.sim-node.config.system.build.toplevel;
        };
      };
    };
}
