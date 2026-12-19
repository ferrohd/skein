# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Platform sim (07 §1, 08 §2): a systemd-nspawn container inside simhost, with two mac80211_hwsim
# phys moved into its network namespace (S2.02). Lean (S1.12): no dashboard by default, and no Nix
# daemon, since the container shares simhost's /nix/store and a node never runs Nix (ADR-010).
# Further trimming is measured in S2.15, against the closure size checks.sim-node-closure reports.
{ config, lib, ... }:
let
  cfg = config.skein;
in
{
  config = lib.mkIf (cfg.enable && cfg.platform == "sim") {
    boot.isContainer = true;
    nix.enable = false;
    skein.services.dashboard.enable = lib.mkDefault false;
  };
}
