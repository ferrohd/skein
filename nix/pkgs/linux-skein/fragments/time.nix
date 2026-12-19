# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Time (07 §5.1, 03 §2): the GNSS module's 3.3 V PPS on a GPIO for chrony.
{ lib, hostPlatform }:
let
  inherit (lib.kernel) module;
in
{
  PPS = module;
  PPS_CLIENT_GPIO = module;
}
// lib.optionalAttrs hostPlatform.isx86_64 {
  # Kernel-timer PPS source: the VM test's stand-in for a GNSS PPS.
  PPS_CLIENT_KTIMER = module;
}
