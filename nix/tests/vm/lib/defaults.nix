# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# What every VM test's machine leaves out (runNixOSTest's `defaults`), imported by each VM test and
# experiment here. No test uses the VM's own network: every `eth0` a script touches is an EUD's, in
# its namespace, and the sim nodes are containers with a system of their own (sim-node).
_: {
  defaults = {
    # nixpkgs turns DHCP off only for its test containers (nixos/lib/testing/nodes.nix:97-100). On a
    # VM, dhcpcd held multi-user.target until QEMU's eth0 had a lease, 6-7 s of each boot, and sent
    # DHCP discovers and IPv4LL probes on the hwsim radios of the root namespace in wmediumd and
    # wpa-supplicant, and gave them IPv4LL addresses (measured 2026-12-26).
    networking.useDHCP = false;
    # Man pages, info and docs, which no test reads: 62-119 MiB of a machine's closure (measured
    # 2026-12-26).
    documentation.enable = false;
    # One machine per test: no VDE switch and no eth1 (the default is [ 1 ],
    # nixos/modules/virtualisation/guest-networking-options.nix:73).
    virtualisation.vlans = [ ];
  };
}
