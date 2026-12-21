# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# treefmt configuration (07 §2): rustfmt, nixfmt, taplo; Nix lint deadnix + statix, Python
# lint + format ruff (S1.14, ADR-085) and workflow lint actionlint (ADR-106). `nix fmt` applies
# their fixes, `checks.treefmt` fails on any change or finding.
_: {
  projectRootFile = "flake.nix";
  programs = {
    rustfmt = {
      enable = true;
      edition = "2024";
    };
    nixfmt.enable = true;
    taplo.enable = true;
    deadnix.enable = true;
    statix = {
      enable = true;
      # Modules set `config.<area>` in separate blocks, one per concern, on purpose.
      disabled-lints = [ "repeated_keys" ];
    };
    # Settings in ruff.toml, so editors and `ruff` outside treefmt agree.
    ruff-check.enable = true;
    ruff-format.enable = true;
    # GitHub workflows: expressions, job references, and shellcheck on `run:` scripts (ADR-106).
    actionlint.enable = true;
  };
  settings = {
    # Files without a formatter (Markdown, licence texts, scripts) are not an error.
    global.on-unmatched = "debug";
    # deadnix and statix rewrite the same files as nixfmt; nixfmt runs last so their edits come
    # out formatted.
    formatter = {
      deadnix.priority = 1;
      statix.priority = 2;
      nixfmt.priority = 3;
      ruff-check.priority = 1;
      ruff-format.priority = 2;
    };
  };
}
