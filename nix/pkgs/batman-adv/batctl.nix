# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# batctl pinned to the same release as the batman-adv module (version.nix).
{ batctl, fetchurl }:
let
  pin = import ./version.nix;
in
batctl.overrideAttrs (_: {
  inherit (pin) version;
  src = fetchurl {
    url = "https://downloads.open-mesh.org/batman/releases/batman-adv-${pin.version}/batctl-${pin.version}.tar.gz";
    hash = pin.hashes.batctl;
  };
})
