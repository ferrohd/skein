# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Storage (07 §5, §5.1): read-only erofs root on dm-verity, /etc overlay, cgroup v2 for podman.
{ lib, ... }:
let
  inherit (lib.kernel) yes module;
in
{
  EROFS_FS = module;
  DM_VERITY = module;
  OVERLAY_FS = module;
  CGROUPS = yes;
  MEMCG = yes;
}
