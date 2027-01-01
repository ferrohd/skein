# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# What every simulator VM test shares (ADR-221 item 5), as a runNixOSTest module: the defaults of every VM test
# (defaults.nix) and one machine, simhost (ADR-090) at the VM tests' size (simhost-size.nix), running skein-sim (its
# package option's default, ADR-221 item 1) and booting `nodeSystem` in its node containers (ADR-098). A function of
# simhost's module, which `callTest` applies (nix/flake/tests.nix), then of the node system, which a test may replace
# (experiments.sim-reboot's has the debug log).
{ simhostModule }:
nodeSystem: {
  imports = [ ./defaults.nix ];
  nodes.machine = {
    imports = [
      simhostModule
      ./simhost-size.nix
    ];
    skein.simhost = {
      enable = true;
      inherit nodeSystem;
    };
  };
}
