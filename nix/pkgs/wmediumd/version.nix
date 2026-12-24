# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Pinned wmediumd, the Mininet-WiFi fork (S1.11, ADR-063): upstream wmediumd has no runtime link
# updates; the fork's wserver socket has them (08 §2.3). The branch has no releases, so the pin is a
# commit, versioned the nixpkgs way: the Makefile's version, "unstable", the commit date.
# A bump re-runs the VM test `wmediumd`, which checks the wserver messages and replies skein-sim
# relies on (08 §2.3), and `checks.header-numbers`, which asserts the numbers skein-sim copies from
# the fork's headers.
{
  version = "0.5-unstable-2026-10-21";
  owner = "ramonfontes";
  repo = "wmediumd";
  branch = "mininet-wifi";
  rev = "63e9fc995cfb260065c7a0d4c2b14f715f224436";
  hash = "sha256-I3Pr9q7SgYxmD01ITP/Q/Kvuo8RXoatwXz6atqP7yFI=";
}
