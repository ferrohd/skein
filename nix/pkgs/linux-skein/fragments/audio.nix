# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Audio and PTT (07 §5.1): the CM108 USB sound card of the NATO 6-pin adapter, its PTT on a CM108
# GPIO read through hidraw, PTT buttons through evdev.
{ lib, ... }:
let
  inherit (lib.kernel) yes module;
in
{
  SND_USB_AUDIO = module;
  USB_HID = module;
  HIDRAW = yes;
  INPUT_EVDEV = module;
}
