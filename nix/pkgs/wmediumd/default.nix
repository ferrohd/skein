# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# wmediumd, the Mininet-WiFi fork (07 §5.2, ADR-063), pinned in version.nix and built unpatched: the
# medium of the simulator's mac80211_hwsim radios, driven by skein-sim over its wserver socket
# (08 §2.3). Only the daemon is built; the fork's tests/ are demo clients.
{
  lib,
  stdenv,
  fetchFromGitHub,
  pkg-config,
  libnl,
  libconfig,
  libevent,
}:
let
  pin = import ./version.nix;
in
stdenv.mkDerivation {
  pname = "wmediumd";
  inherit (pin) version;

  src = fetchFromGitHub {
    inherit (pin)
      owner
      repo
      rev
      hash
      ;
  };

  nativeBuildInputs = [ pkg-config ];
  buildInputs = [
    libnl
    libconfig
    libevent
  ];

  makeFlags = [
    "-C"
    "wmediumd"
    # `wmediumd -V` reports the pin instead of the Makefile's "0.5".
    ''VERSION_STR="\"${pin.version}\""''
  ];
  enableParallelBuilding = true;

  installPhase = ''
    runHook preInstall
    install -Dm755 wmediumd/wmediumd -t $out/bin
    runHook postInstall
  '';

  passthru = { inherit pin; };

  meta = {
    description = "Wireless medium simulator for mac80211_hwsim, Mininet-WiFi fork (Skein pin)";
    homepage = "https://github.com/ramonfontes/wmediumd/tree/mininet-wifi";
    # The file headers: GPL version 2 or (at your option) any later version.
    license = lib.licenses.gpl2Plus;
    mainProgram = "wmediumd";
    platforms = lib.platforms.linux;
  };
}
