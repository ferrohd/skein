# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Out-of-tree batman-adv kernel module, pinned release (version.nix). Call with the kernel's
# package set: `linuxPackages.callPackage ./nix/pkgs/batman-adv { }`.
{
  lib,
  stdenv,
  fetchurl,
  kernel,
  kernelModuleMakeFlags,
  patches ? [ ],
}:
let
  pin = import ./version.nix;
in
stdenv.mkDerivation {
  pname = "batman-adv";
  version = "${pin.version}-${kernel.version}";

  src = fetchurl {
    url = "https://downloads.open-mesh.org/batman/releases/batman-adv-${pin.version}/batman-adv-${pin.version}.tar.gz";
    hash = pin.hashes.batman-adv;
  };

  inherit patches;

  nativeBuildInputs = kernel.moduleBuildDependencies;
  makeFlags = kernelModuleMakeFlags ++ [
    "KERNELPATH=${kernel.dev}/lib/modules/${kernel.modDirVersion}/build"
  ];
  hardeningDisable = [ "pic" ];

  preBuild = ''
    sed -i -e "s,INSTALL_MOD_DIR=,INSTALL_MOD_PATH=$out INSTALL_MOD_DIR=," \
      -e /depmod/d Makefile
  '';

  passthru.pin = pin;

  meta = {
    description = "B.A.T.M.A.N. advanced routing kernel module (Skein pin ${pin.version})";
    homepage = "https://www.open-mesh.org/projects/batman-adv/wiki";
    license = lib.licenses.gpl2Only;
    platforms = lib.platforms.linux;
  };
}
