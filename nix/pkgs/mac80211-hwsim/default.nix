# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The simulator's mac80211_hwsim (08 §2.1, ADR-088): the module of the kernel it is built for, from
# that kernel's own source, with Skein's patches: A-MPDU tx status, so rate control keeps learning
# once a Block Ack session starts; frames through the TXQ scheduler (ADR-139); short control frames
# from wmediumd (ADR-164); and a TBTT beaconed once when mesh synchronisation sets the TSF back
# (ADR-174). Installed to updates/, which depmod searches first, so it shadows the in-tree module.
# Call with the kernel's package set (scope: `hwsimFor`). nixpkgs' kernel patches leave
# drivers/net/wireless/virtual/ alone, so the rest equals the in-tree module.
{
  stdenv,
  kernel,
  kernelModuleMakeFlags,
}:
let
  dir = "drivers/net/wireless/virtual";
in
stdenv.mkDerivation {
  pname = "mac80211-hwsim-skein";
  inherit (kernel) version;

  inherit (kernel) src;
  # Only hwsim's directory of the kernel tree.
  unpackPhase = ''
    runHook preUnpack
    mkdir source
    tar -xf "$src" -C source --strip-components=1 --wildcards '*/${dir}/*'
    runHook postUnpack
  '';
  sourceRoot = "source";

  # Without fuzz, so a kernel whose hwsim the patch no longer fits fails the build.
  patches = [
    ./patches/0001-wifi-mac80211_hwsim-report-A-MPDU-tx-status.patch
    ./patches/0002-wifi-mac80211_hwsim-take-frames-through-the-TXQ-scheduler.patch
    ./patches/0003-wifi-mac80211_hwsim-take-short-control-frames-from-userspace.patch
    ./patches/0004-wifi-mac80211_hwsim-beacon-a-TBTT-once-when-the-TSF-is-set-back.patch
  ];
  patchFlags = [
    "-p1"
    "-F0"
  ];

  nativeBuildInputs = kernel.moduleBuildDependencies;
  makeFlags = kernelModuleMakeFlags ++ [
    "-C"
    "${kernel.dev}/lib/modules/${kernel.modDirVersion}/build"
    "M=$(NIX_BUILD_TOP)/source/${dir}"
    "CONFIG_MAC80211_HWSIM=m"
    # The directory's other module.
    "CONFIG_VIRT_WIFI="
  ];
  buildFlags = [ "modules" ];

  installPhase = ''
    runHook preInstall
    install -Dm444 ${dir}/mac80211_hwsim.ko -t $out/lib/modules/${kernel.modDirVersion}/updates
    runHook postInstall
  '';

  meta = {
    description = "mac80211_hwsim with Skein's patches, for the simulator (ADR-088)";
    inherit (kernel.meta) license platforms;
  };
}
