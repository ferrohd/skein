# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Watchdog (07 §5.1, B2): a hardware watchdog driver per platform for systemd's RuntimeWatchdogSec.
# The x86-bench box's driver is added when the box is chosen (WPR.1).
{ lib, hostPlatform }:
let
  inherit (lib.kernel) yes module;
in
{
  WATCHDOG = yes;
}
// lib.optionalAttrs hostPlatform.isx86_64 {
  # QEMU's i6300ESB: the watchdog of the VM tests (T27-VM, S8.07).
  I6300ESB_WDT = module;
}
// lib.optionalAttrs hostPlatform.isAarch64 {
  # AM67A: K3 RTI watchdog (verify on the chosen kit, 07 §5.1).
  K3_RTI_WATCHDOG = module;
}
