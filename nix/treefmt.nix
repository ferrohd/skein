# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# treefmt configuration (07 §2): rustfmt + nixfmt + taplo.
_: {
  projectRootFile = "flake.nix";
  programs = {
    rustfmt = {
      enable = true;
      edition = "2024";
    };
    nixfmt.enable = true;
    taplo.enable = true;
  };
  # Files without a formatter (Markdown, licence texts, scripts) are not an error.
  settings.global.on-unmatched = "debug";
}
