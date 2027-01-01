# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# One module of the kernel it is built for, from that kernel's own source with Skein's patches (ADR-221 item 6):
# Skein's cfg80211 (ADR-109) and the simulator's mac80211_hwsim (ADR-088). Only the module's directory of the kernel
# tree is unpacked; the patches apply without fuzz, so a kernel whose module one no longer fits fails the build. The
# rest equals the in-tree module only as long as nixpkgs' own kernel patches leave that directory alone, which the build
# checks. Installed to updates/, which depmod searches first, so it shadows the in-tree module (ADR-082). Call with the
# kernel's package set (`kernelPackages.callPackage`), then with the module's description.
{
  lib,
  stdenv,
  kernel,
  kernelModuleMakeFlags,
}:
{
  pname,
  # The module's directory in the kernel tree and its name there (`${dir}/${module}.ko`).
  dir,
  module,
  patches,
  # Kbuild options: the module's own (`CONFIG_…=m`) and, cleared, the directory's parts it must not build.
  config,
  description,
}:
let
  # nixpkgs' patches to the kernel, which the in-tree module is built with and this one is not.
  kernelPatchFiles = map (p: p.patch) (lib.filter (p: p.patch != null) kernel.kernelPatches);
in
stdenv.mkDerivation {
  inherit pname patches;
  inherit (kernel) version src;

  unpackPhase = ''
    runHook preUnpack
    mkdir source
    tar -xf "$src" -C source --strip-components=1 --wildcards '*/${dir}/*'
    runHook postUnpack
  '';
  sourceRoot = "source";

  patchFlags = [
    "-p1"
    "-F0"
  ];
  postPatch = ''
    for patch in ${lib.concatStringsSep " " kernelPatchFiles}; do
      if grep -q '^+++ [^/]*/${dir}/' "$patch"; then
        echo "$patch changes ${dir}/: Skein's ${module} would leave it out" >&2
        exit 1
      fi
    done
  '';

  nativeBuildInputs = kernel.moduleBuildDependencies;
  makeFlags =
    kernelModuleMakeFlags
    ++ [
      "-C"
      "${kernel.dev}/lib/modules/${kernel.modDirVersion}/build"
      "M=$(NIX_BUILD_TOP)/source/${dir}"
    ]
    ++ config;
  buildFlags = [ "modules" ];

  installPhase = ''
    runHook preInstall
    install -Dm444 ${dir}/${module}.ko -t $out/lib/modules/${kernel.modDirVersion}/updates
    runHook postInstall
  '';

  meta = {
    inherit description;
    inherit (kernel.meta) license platforms;
  };
}
