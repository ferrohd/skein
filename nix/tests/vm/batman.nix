# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `batman` (S1.09, ADR-082): the pinned batman-adv module is loaded at boot from updates/,
# shadowing the stock in-tree module; batctl and the module report the pinned release; the module
# has the features 04 §5 uses; two nodes in network namespaces form a B.A.T.M.A.N. V mesh over veth.
# Script: batman.py.
{
  pkgs,
  kernelModule,
  batmanModule,
}:
pkgs.testers.runNixOSTest {
  name = "batman";
  imports = [ ./lib/defaults.nix ];
  nodes.machine = {
    imports = [
      kernelModule
      batmanModule
    ];
    skein = {
      kernel.enable = true;
      batman.enable = true;
    };
  };

  testScript =
    { nodes, ... }:
    import ./lib/script.nix ./batman.py {
      pin_version = (import ../../pkgs/batman-adv/version.nix).version;
      # The kernel the machine boots, whichever module selects it.
      kernel_release = nodes.machine.boot.kernelPackages.kernel.modDirVersion;
    };
}
