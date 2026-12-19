# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Video (07 §5.1, ADR-062; used from the hardware phase on, V-PLT-6): the Wave5 H.264 encoder and
# the TI CSI-RX capture path of the AM67A (J722S). aarch64 only.
{ lib, hostPlatform }:
let
  inherit (lib.kernel) yes module;
in
lib.optionalAttrs hostPlatform.isAarch64 {
  VIDEO_WAVE_VPU = module;
  VIDEO_TI_J721E_CSI2RX = module;
  VIDEO_CADENCE_CSI2RX = module;
  PHY_CADENCE_DPHY_RX = module;
  MEDIA_CONTROLLER = yes;
  VIDEO_V4L2_SUBDEV_API = yes;
}
