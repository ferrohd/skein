# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Pinned batman-adv release (S0.10, ADR-011/ADR-038): latest upstream release at bootstrap.
# batctl is pinned to the same release. Bump both together; the fast-repair patch (S5) must
# apply to the pinned release.
{
  version = "2026.4";
  hashes = {
    batman-adv = "sha256-AihI5FDjrOKedRDu/A+Hbk98eAvVJzbvLIA1np4zOiA=";
    batctl = "sha256-otqlAdMGrPMGIZQiietlGi8XTyDnFPcDWdKfsyuqLTM=";
  };
}
