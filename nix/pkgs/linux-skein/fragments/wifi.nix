# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Wi-Fi (07 §5.1): cfg80211/mac80211 with 802.11s, the drivers of the candidate cards (ADR-061),
# mac80211_hwsim for the simulator and VM tests (08 §2), debugfs for radar injection (T24).
{ lib, ... }:
let
  inherit (lib.kernel) yes module;
in
{
  CFG80211 = module;
  MAC80211 = module;
  # 802.11s mesh points mesh24 and mesh5 (04 §4).
  MAC80211_MESH = yes;
  # AW7916 (MT7916), AW7990 (MT7990 + MT7976CN), Compex WLE7002E25 (QCN6224/QCN9274) (ADR-061).
  MT7915E = module;
  MT7996E = module;
  ATH12K = module;
  # Simulator and VM tests (08 §2, §4).
  MAC80211_HWSIM = module;
  # Radar injection: hwsim `dfs_simulate_radar` in the sim, driver debugfs on benches (T24, ADR-063).
  DEBUG_FS = yes;
  CFG80211_DEBUGFS = yes;
  MAC80211_DEBUGFS = yes;
}
