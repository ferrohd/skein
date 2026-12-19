# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's packages (07 §3): the crates (nix/rust.nix), the kernel, the pinned batman-adv and batctl,
# and wpa_supplicant (ADR-084).
_: {
  perSystem =
    { pkgs, rust, ... }:
    let
      linuxSkein = import ../pkgs/linux-skein {
        inherit pkgs;
        inherit (pkgs) lib;
      };
    in
    {
      packages = rust.packages // {
        linux-skein = linuxSkein.kernel;
        batman-adv = linuxSkein.packages.callPackage ../pkgs/batman-adv { };
        batctl = pkgs.callPackage ../pkgs/batman-adv/batctl.nix { };
        wpa-supplicant = pkgs.callPackage ../pkgs/wpa-supplicant { };
      };
    };
}
