# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's cfg80211 (ADR-109): the module of the kernel it is built for, from that kernel's own
# source, with Skein's patches:
# - 0001 shares DFS state only among the wiphys of one network namespace, so the simulator's nodes,
#   one namespace each in one kernel, keep their own CAC and radar (08 §2.2; ADR-109);
# - 0002 accepts a mesh point's IGTKs again (key indexes 4 and 5), which Linux refuses since 7.3, so
#   PMF protects the mesh's group-addressed management frames (04 §4.1; ADR-131). Dropped once
#   the kernel has the fix.
# - 0003 acts on a released netlink socket only in its own network namespace, so a supplicant that
#   exits on one simulator node no longer takes another node's mesh down when their sockets have
#   the same port ID (ADR-160). Dropped once the kernel has the fix.
# Installed to updates/, which depmod searches first, so it shadows the in-tree module, as batman-adv
# does (ADR-082). Call with the kernel's package set (scope: `cfg80211For`). The rest equals the
# in-tree module, regdb certificates included: nixpkgs' kernel patches leave net/wireless/ alone, and
# the build fails the day one does not.
{
  lib,
  stdenv,
  kernel,
  kernelModuleMakeFlags,
}:
let
  dir = "net/wireless";
  # nixpkgs' patches to the kernel, which the in-tree module is built with and this one is not.
  kernelPatchFiles = map (p: p.patch) (lib.filter (p: p.patch != null) kernel.kernelPatches);
in
stdenv.mkDerivation {
  pname = "cfg80211-skein";
  inherit (kernel) version;

  inherit (kernel) src;
  # Only cfg80211's directory of the kernel tree, with the regdb certificates it builds in.
  unpackPhase = ''
    runHook preUnpack
    mkdir source
    tar -xf "$src" -C source --strip-components=1 --wildcards '*/${dir}/*'
    runHook postUnpack
  '';
  sourceRoot = "source";

  # Without fuzz, so a kernel whose cfg80211 a patch no longer fits fails the build, as one that
  # already has 0002's change does.
  patches = [
    ./patches/0001-wifi-cfg80211-share-DFS-state-only-within-a-network-namespace.patch
    ./patches/0002-wifi-cfg80211-allow-IGTK-key-indexes-on-mesh-points.patch
    ./patches/0003-wifi-nl80211-match-a-released-socket-only-in-its-network-namespace.patch
  ];
  patchFlags = [
    "-p1"
    "-F0"
  ];
  postPatch = ''
    for patch in ${lib.concatStringsSep " " kernelPatchFiles}; do
      if grep -q '^+++ [^/]*/${dir}/' "$patch"; then
        echo "$patch changes ${dir}/: Skein's cfg80211 would leave it out" >&2
        exit 1
      fi
    done
  '';

  nativeBuildInputs = kernel.moduleBuildDependencies;
  makeFlags = kernelModuleMakeFlags ++ [
    "-C"
    "${kernel.dev}/lib/modules/${kernel.modDirVersion}/build"
    "M=$(NIX_BUILD_TOP)/source/${dir}"
    "CONFIG_CFG80211=m"
    # The directory's parts built into the kernel itself, which a module build must not make again.
    "CONFIG_WEXT_CORE="
    "CONFIG_WEXT_PROC="
    "CONFIG_WEXT_PRIV="
  ];
  buildFlags = [ "modules" ];

  installPhase = ''
    runHook preInstall
    install -Dm444 ${dir}/cfg80211.ko -t $out/lib/modules/${kernel.modDirVersion}/updates
    runHook postInstall
  '';

  meta = {
    description = "cfg80211 with Skein's patches: DFS state and released sockets per network namespace, mesh IGTKs (ADR-109, ADR-131, ADR-160)";
    inherit (kernel.meta) license platforms;
  };
}
