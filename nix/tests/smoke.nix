# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Trivial NixOS VM test (S0.07): proves that VM tests run in CI and reports whether the
# guest is accelerated by KVM (execution plan risk E-1). Set requireKvm = false to accept
# TCG emulation (the documented fallback).
{
  pkgs,
  kernelModule,
  requireKvm ? true,
}:
pkgs.testers.runNixOSTest {
  name = "smoke";
  nodes.machine.imports = [ kernelModule ];
  testScript = ''
    machine.wait_for_unit("multi-user.target")
    virt = machine.succeed("systemd-detect-virt || true").strip()
    print(f"guest virtualisation: {virt}")
    ${pkgs.lib.optionalString requireKvm ''assert virt == "kvm", f"expected KVM acceleration, got {virt!r}"''}
  '';
}
