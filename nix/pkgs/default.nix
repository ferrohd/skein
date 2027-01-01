# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's package scope (ADR-085 item 7): every Skein package is wired here, once. The flake outputs,
# the checks, the VM tests and the NixOS modules all take them from this scope, built from their own
# nixpkgs. A scope, not an overlay: nixpkgs' packages of the same name (e.g. `wpa_supplicant`) stay
# untouched for every other consumer.
#
# The crates need two flake inputs, crane and rust-overlay's `mkRustBin` (`rustInputs`): the flake
# passes them to its own scope and, through `lib.modules.importApply`, to nix/modules/packages.nix,
# which builds the scope, crates included, from a configuration's nixpkgs for every Skein module
# (ADR-099, ADR-221). Without them the scope has no `rust`.
{
  pkgs,
  rustInputs ? null,
}:
let
  inherit (pkgs) lib;
in
lib.makeScope pkgs.newScope (
  self:
  {
    # The kernel (07 §5.1, ADR-082): its package set, the requirements of ./linux-skein/fragments and
    # the configuration check.
    linuxSkein = import ./linux-skein { inherit lib pkgs; };
    linux-skein = self.linuxSkein.kernel;

    # The pinned out-of-tree batman-adv, built for a kernel package set (a node builds it for the kernel
    # it boots); `batman-adv` is the one for linux-skein.
    batmanAdvFor = kernelPackages: kernelPackages.callPackage ./batman-adv { };
    batman-adv = self.batmanAdvFor self.linuxSkein.packages;
    # nixpkgs' batctl at the same pin; passed explicitly, the scope's own `batctl` would be itself.
    batctl = self.callPackage ./batman-adv/batctl.nix { inherit (pkgs) batctl; };

    # wpa_supplicant 2.12.2 with the mesh patch set (ADR-084).
    wpa-supplicant = self.callPackage ./wpa-supplicant { };

    # wmediumd, the Mininet-WiFi fork: the simulator's medium (ADR-063).
    wmediumd = self.callPackage ./wmediumd { };

    # The simulator's patched mac80211_hwsim (ADR-088), built for a kernel package set like batman-adv;
    # `mac80211-hwsim` is the one for linux-skein.
    hwsimFor = kernelPackages: kernelPackages.callPackage ./mac80211-hwsim { };
    mac80211-hwsim = self.hwsimFor self.linuxSkein.packages;

    # cfg80211 with Skein's patches keeping DFS state per network namespace (ADR-109), accepting
    # a mesh point's IGTKs (ADR-131) and acting on a released netlink socket only in its own
    # namespace (ADR-160), built for a kernel package set like batman-adv; the
    # linux-skein module loads it wherever linux-skein boots. `cfg80211` is the one for linux-skein.
    cfg80211For = kernelPackages: kernelPackages.callPackage ./cfg80211 { };
    cfg80211 = self.cfg80211For self.linuxSkein.packages;
  }
  // lib.optionalAttrs (rustInputs != null) {
    # The Rust workspace (07 §3): binaries in release, the workspace checks in dev profile.
    rust = import ./rust {
      inherit pkgs;
      inherit (rustInputs) crane mkRustBin;
    };
  }
)
