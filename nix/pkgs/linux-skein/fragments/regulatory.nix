# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Regulatory guards (05 §5.1, ADR-082; risk:high): cfg80211 loads only a signed regulatory.db, the
# stock wireless-regdb is verified with the keys built into the kernel, and no option relaxes the
# no-initiate-radiation rules. The Skein key directory (CFG80211_EXTRA_REGDB_KEYDIR) follows with
# the custom skein-ham regdb (L5).
{ lib, ... }:
let
  inherit (lib.kernel) yes no;
in
{
  CFG80211_REQUIRE_SIGNED_REGDB = yes;
  CFG80211_USE_KERNEL_REGDB_KEYS = yes;
  CFG80211_REG_RELAX_NO_IR = no;
  CFG80211_REG_CELLULAR_HINTS = no;
}
