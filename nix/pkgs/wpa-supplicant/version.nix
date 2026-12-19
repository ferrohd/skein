# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Pinned wpa_supplicant release (S1.10, ADR-084): 2.12.2 carries the SAE and mesh-SAE fixes of
# 2.12.1/2.12.2 that the nixpkgs 26.11 package (2.12) lacks. The tarball's signature was checked
# against the hostap release key when pinning (Jouni Malinen <j@w1.fi>; it also signed 2.12).
# A bump re-checks every patch in patches.nix (rebased ones by hand) and runs the VM test.
{
  version = "2.12.2";
  hash = "sha256-aTVculQYsb7vuwqx3uhRathjsZq6uUKyJTW2zREwEsU=";
  signingKey = "EC4AA0A991A5F2464582D52D2B6EF432EFC895FA";
}
