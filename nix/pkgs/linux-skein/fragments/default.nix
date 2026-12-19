# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Kernel config fragments of linux-skein (07 §5.1, ADR-082): what Skein needs from the kernel, per
# area, in nixpkgs' structured-config values (lib.kernel), so the same attribute sets can become
# `structuredExtraConfig` the day linux-skein builds its own kernel. Until then they are
# requirements, checked against the stock kernel's config (checks.kernel-config, VM test kernel):
# `module` is met by m or y, `yes` only by y, `no` by n or an unset option.
{ lib, hostPlatform }:
let
  area = file: import file { inherit lib hostPlatform; };
in
{
  wifi = area ./wifi.nix;
  regulatory = area ./regulatory.nix;
  network = area ./network.nix;
  storage = area ./storage.nix;
  sim = area ./sim.nix;
  eud = area ./eud.nix;
  audio = area ./audio.nix;
  time = area ./time.nix;
  watchdog = area ./watchdog.nix;
  video = area ./video.nix;
}
