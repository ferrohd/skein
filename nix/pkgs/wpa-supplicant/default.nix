# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's wpa_supplicant (07 §5.2, ADR-063, ADR-084): the pinned release (version.nix) with the
# mesh patches of patches.nix, on top of nixpkgs' package and its own patches. Lean: Skein drives
# it through the control socket and uses SAE mesh only, so no D-Bus and no PC/SC (smart cards);
# wpa_cli keeps readline. nixpkgs' patches apply as nixpkgs applies them: its backports of hostap
# fixes may carry master's context (ADR-170). Skein's apply after them without fuzz, so a context
# change fails the build.
{
  lib,
  wpa_supplicant,
  fetchurl,
}:
let
  pin = import ./version.nix;
  manifest = import ./patches.nix;
in
(wpa_supplicant.override {
  dbusSupport = false;
  withPcsclite = false;
}).overrideAttrs
  (old: {
    inherit (pin) version;
    src = fetchurl {
      url = "https://w1.fi/releases/wpa_supplicant-${pin.version}.tar.gz";
      inherit (pin) hash;
    };
    postPatch =
      lib.concatMapStrings (p: ''
        echo "applying patch ${p.file}"
        patch -p1 -F0 --no-backup-if-mismatch -i ${./patches + "/${p.file}"}
      '') manifest.patches
      + (old.postPatch or "");
    passthru = old.passthru // {
      inherit pin manifest;
    };
  })
