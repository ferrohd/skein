# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's packages (07 §3), from the package scope (nix/pkgs, ADR-085): the crates, the kernel, the
# pinned batman-adv and batctl, Skein's cfg80211 (ADR-109), wpa_supplicant (ADR-084), wmediumd
# (ADR-063, ADR-087) and the simulator's mac80211_hwsim (ADR-088).
_: {
  perSystem =
    { skeinPkgs, ... }:
    {
      packages = skeinPkgs.rust.packages // {
        inherit (skeinPkgs)
          linux-skein
          batman-adv
          batctl
          cfg80211
          wpa-supplicant
          wmediumd
          mac80211-hwsim
          ;
      };
    };
}
