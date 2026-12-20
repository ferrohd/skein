# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Platform modules (07 §1, ADR-085): one per value of skein.platform. All are imported and each
# applies only on its own platform, because `imports` cannot depend on `config`. The reference node
# (nix/tests/reference-node.nix) disables them by this key, so it stays the skein module's defaults.
{
  key = "skein/platforms";
  imports = [
    ./sim.nix
    ./sim-static-mesh.nix
  ];
}
