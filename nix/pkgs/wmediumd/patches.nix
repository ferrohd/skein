# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's own patches to the pinned wmediumd fork (ADR-087), applied in this order. Each is a commit on
# top of the pin (version.nix), exported with `git format-patch`; once merged here it is offered to the
# fork (`upstream`), and a bump drops the patches the fork has taken.
{
  patches = [
    {
      file = "0001-wserver-add-a-one-way-SNR-update.patch";
      issue = 199;
      purpose = "ONE_WAY_SNR_UPDATE: the SNR of one direction of a link (08 §2.3)";
      # The fork's pull request, once offered.
      upstream = null;
    }
  ];
}
