# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# linux-skein (07 §5.1, ADR-062, ADR-082): the latest stable mainline kernel. Today it is nixpkgs'
# stock linuxPackages_latest, prebuilt by Hydra: its configuration already meets every requirement
# in ./fragments, which checks.kernel-config verifies for each system. The day a fragment must differ
# from the stock configuration (SoM patches at G1, a missing option), linux-skein builds its own:
# `linux_latest.override { structuredExtraConfig = <the differing fragments>; }`, built by a separate
# CI job and cached in Cachix (ADR-082).
#
# The series is pinned: 7.4.x point releases arrive with flake.lock updates, a new series fails
# checks.kernel-config until `series` is bumped here together with the N17 re-checks (out-of-tree
# batman-adv + fast-repair patch, Skein's cfg80211 and mac80211_hwsim patches, wpa_supplicant
# patches, Wave5 firmware; ADR-062, ADR-170).
{ lib, pkgs }:
let
  series = "7.4";
  packages = pkgs.linuxPackages_latest;
  requirements = import ./fragments {
    inherit lib;
    inherit (pkgs.stdenv) hostPlatform;
  };
in
{
  inherit series packages requirements;
  inherit (packages) kernel;

  # The stock configuration against the fragments, every option known to Kconfig, and the series.
  check =
    pkgs.runCommand "linux-skein-config-${packages.kernel.version}"
      {
        nativeBuildInputs = [ pkgs.python3 ];
        requirements = builtins.toJSON requirements;
        passAsFile = [ "requirements" ];
        inherit (packages.kernel) src configfile version;
      }
      ''
        mkdir kconfig
        tar -xf "$src" -C kconfig --wildcards '*/Kconfig*'
        python3 ${./check.py} \
          --requirements "$requirementsPath" --config "$configfile" --kconfig kconfig \
          --series ${series} --version "$version"
        touch $out
      '';
}
