# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# wmediumd, the Mininet-WiFi fork (07 §5.2, ADR-063), pinned in version.nix, with Skein's patches of
# patches.nix (ADR-087): the medium of the simulator's mac80211_hwsim radios, driven by skein-sim over
# its wserver socket (08 §2.3). Only the daemon is built; the fork's tests/ are demo clients. The check
# phase tests the rate model of patch 0003 against tools/wifi-rates-reference, the lost records of
# patch 0006's frame records and the medium of patches 0008 and 0009, and loads a configuration of each mode
# under valgrind (check/).
{
  lib,
  stdenv,
  fetchFromGitHub,
  pkg-config,
  libnl,
  libconfig,
  libevent,
  python3,
  valgrind,
}:
let
  pin = import ./version.nix;
  manifest = import ./patches.nix;
  listed = lib.sort lib.lessThan (map (p: p.file) manifest.patches);
  # git keeps no empty directory: no patches/ is no patches.
  present = lib.optionals (builtins.pathExists ./patches) (
    lib.sort lib.lessThan (builtins.attrNames (builtins.readDir ./patches))
  );
in
assert lib.assertMsg (
  listed == present
) "nix/pkgs/wmediumd: patches/ (${toString present}) differs from patches.nix (${toString listed})";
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

  # Without fuzz, so a patch that no longer fits the pin fails the build.
  patches = map (p: ./patches + "/${p.file}") manifest.patches;
  patchFlags = [
    "-p1"
    "-F0"
  ];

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

  # The rate model (rates.o, per.o) against the vectors of the independent reference. The frame
  # records' lost counts (frames.o, #362), their readers on a socket under $TMPDIR. The medium's tries
  # (medium.o, #408) on hand-made frames with a clock of the test's own. Then loading a
  # configuration reads no uninitialised memory (#209): valgrind exits 99 on an error, and wmediumd
  # without mac80211_hwsim stops after loading, with 1.
  doCheck = true;
  nativeCheckInputs = [
    python3
    valgrind
  ];
  checkPhase = ''
    runHook preCheck
    python3 ${../../../tools/wifi-rates-reference} > vectors.json
    $CC -std=gnu11 -O2 -Wall -Wextra -Werror -I wmediumd -o rates-check ${./check/rates-check.c} \
      wmediumd/rates.o wmediumd/per.o -lm
    python3 ${./check/check.py} ./rates-check vectors.json
    $CC -std=gnu11 -O2 -Wall -Wextra -Werror -I wmediumd -o frames-check ${./check/frames-check.c} \
      wmediumd/frames.o
    ./frames-check "$TMPDIR/frames-check.sock"
    $CC -std=gnu11 -O2 -Wall -Wextra -Werror -I wmediumd -o medium-check ${./check/medium-check.c} \
      wmediumd/medium.o wmediumd/rates.o wmediumd/per.o -lm
    ./medium-check
    for config in ${./check}/*.cfg; do
      status=0
      valgrind -q --error-exitcode=99 wmediumd/wmediumd -c "$config" > /dev/null 2> valgrind.log || status=$?
      if [ "$status" -ne 1 ]; then
        cat valgrind.log
        echo "wmediumd -c $config: exit status $status, expected 1"
        exit 1
      fi
    done
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 wmediumd/wmediumd -t $out/bin
    runHook postInstall
  '';

  passthru = { inherit pin manifest; };

  meta = {
    description = "Wireless medium simulator for mac80211_hwsim, Mininet-WiFi fork (Skein pin and patches)";
    homepage = "https://github.com/ramonfontes/wmediumd/tree/mininet-wifi";
    # The file headers: GPL version 2 or (at your option) any later version.
    license = lib.licenses.gpl2Plus;
    mainProgram = "wmediumd";
    platforms = lib.platforms.linux;
  };
}
