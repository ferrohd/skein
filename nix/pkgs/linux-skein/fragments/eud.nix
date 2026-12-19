# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# EUD (07 §5.1, §7.4): USB gadget via configfs, NCM in configuration 1 with an ECM fallback; the
# host MAC from the 24AA02E48 EUI-48 EEPROM on I²C.
{ lib, hostPlatform }:
let
  inherit (lib.kernel) yes module;
in
{
  USB_CONFIGFS = module;
  USB_LIBCOMPOSITE = module;
  # configfs loads the function modules on demand (`usbfunc:ncm`, `usbfunc:ecm`).
  USB_F_NCM = module;
  USB_F_ECM = module;
  I2C_CHARDEV = module;
  EEPROM_AT24 = module;
}
// lib.optionalAttrs hostPlatform.isx86_64 {
  # Software USB controller for gadget tests in VMs.
  USB_DUMMY_HCD = module;
}
// lib.optionalAttrs hostPlatform.isAarch64 {
  USB_CONFIGFS_NCM = yes;
  USB_CONFIGFS_ECM = yes;
  # AM67A (J722S): USB0 is a DWC3 dual-role port, USB1 a Cadence USB3 port; which one is the
  # kit's USB-C port is settled at G1 (06).
  USB_DWC3 = module;
  USB_DWC3_AM62 = module;
  USB_DWC3_DUAL_ROLE = yes;
  USB_CDNS3 = module;
  USB_CDNS3_GADGET = yes;
  USB_CDNS3_TI = module;
}
