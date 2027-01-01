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
  imports = [ ./lib/defaults.nix ];
  nodes.machine = {
    imports = [ kernelModule ];
    skein.kernel.enable = true;
  };
  testScript = import ./lib/script.nix ./smoke.py { require_kvm = requireKvm; };
}
