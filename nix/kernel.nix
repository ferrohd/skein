# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Kernel policy (ADR-062, amends ADR-011): track the latest stable mainline kernel, not LTS.
# The exact version is pinned per Skein release through flake.lock (nixpkgs nixos-26.11); every
# bump must rebuild the out-of-tree batman-adv (+ fast-repair patch, S5) and the patched
# wpa_supplicant (ADR-063). A weekly CI job builds the next kernel early (S2.16).
# S1.08 replaces this with `linux-skein` (config fragments) on top of the same kernel.
pkgs: pkgs.linuxPackages_latest
