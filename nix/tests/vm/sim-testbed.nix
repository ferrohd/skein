# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# VM test `sim-testbed` (S2.02; ADR-090, ADR-093, ADR-096, ADR-098): skein-sim builds a run's
# testbed on simhost. For each node, a network namespace holds its two hwsim radios and, for a node
# with an EUD, its EUD port, with the EUD's own namespace on the other end; the node's container
# boots `nodeSystem` (the flake's `sim-node`) in it. Teardown leaves nothing, a killed run leaves no
# radios, and every run starts from fresh radios and fresh containers. Script: sim-testbed.py.
{
  pkgs,
  skeinSim,
  simhostModule,
  nodeSystem,
}:
let
  node = id: x: extra: ''
    [[nodes]]
    id = ${toString id}
    trajectory = { kind = "static", pos = [${x}, 0.0], height_m = 1.5 }
    ${extra}
  '';
  # Node 1 with its EUD plugged in, node 4 without an EUD, node 7 with its EUD unplugged.
  nodes =
    node 1 "0.0" "eud = { attached = true }"
    + node 4 "100.0" ""
    + node 7 "200.0" "eud = { attached = false }";
  scenario =
    name: duration:
    pkgs.writeText "${name}.toml" ''
      name = "${name}"
      duration_s = ${toString duration}
      seed = 1
      ${nodes}
    '';
in
pkgs.testers.runNixOSTest {
  name = "sim-testbed";
  imports = [ ./lib/defaults.nix ];
  nodes.machine = {
    imports = [
      simhostModule
      ./lib/simhost-size.nix
    ];
    skein.simhost = {
      enable = true;
      package = skeinSim;
      inherit nodeSystem;
    };
    # lsattr, to see the flag NixOS sets on each container root's /var/empty.
    environment.systemPackages = [ pkgs.e2fsprogs ];
  };

  testScript = import ./lib/script.nix ./sim-testbed.py {
    # Held until the test stops it.
    held = "${scenario "testbed" 3600}";
    # Ends by itself.
    short = "${scenario "testbed-short" 5}";
    nodes = {
      "1" = "attached";
      "4" = "none";
      "7" = "detached";
    };
    guest_files = "${./lib/guest_files.py}";
  };
}
