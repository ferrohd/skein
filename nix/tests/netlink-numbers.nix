# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Check (ADR-093): every netlink number the crates write by hand equals the pinned sources' headers, one
# `_Static_assert` each (netlink-numbers.py): hwsim's from the patched module's source (ADR-088), nl80211's
# from linux-skein's, batman-adv's genl from the pinned release. Nothing is built: the sources are those
# the packages build, unpacked and patched, and only the C compiler's front end reads them.
{
  pkgs,
  linux-skein,
  mac80211-hwsim,
  batman-adv,
}:
let
  inherit (pkgs) lib;
  crates = lib.fileset.toSource {
    root = ../..;
    fileset = ../../crates;
  };
  # A package's source as its build sees it, which needs none of the build's inputs (the kernel's build
  # tree among them).
  sourceOf =
    pkg:
    (pkgs.srcOnly pkg).overrideAttrs {
      nativeBuildInputs = [ ];
      makeFlags = [ ];
    };
  nl80211 = "include/uapi/linux/nl80211.h";
  # nixpkgs' patches to linux-skein, which the header from its tarball would lack.
  kernelPatches = map (p: p.patch) (lib.filter (p: p.patch != null) linux-skein.kernelPatches);
in
pkgs.runCommandCC "netlink-numbers"
  {
    nativeBuildInputs = [ pkgs.python3 ];
    kernelSrc = linux-skein.src;
  }
  ''
    for patch in ${lib.concatStringsSep " " kernelPatches}; do
      if grep -q '^+++ [^/]*/${nl80211}' "$patch"; then
        echo "$patch changes ${nl80211}: the check would read it unpatched" >&2
        exit 1
      fi
    done
    tar -xf "$kernelSrc" --strip-components=1 --wildcards '*/${nl80211}'
    python3 ${./netlink-numbers.py} ${crates} \
      --hwsim ${sourceOf mac80211-hwsim}/drivers/net/wireless/virtual/mac80211_hwsim.h \
      --nl80211 ${nl80211} \
      --batman-adv ${sourceOf batman-adv}/include/uapi/linux/batman_adv.h
    touch $out
  ''
