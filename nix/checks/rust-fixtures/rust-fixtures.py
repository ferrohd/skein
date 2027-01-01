# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check rust-fixtures (ADR-077, ADR-221): every file in fixtures.nix (beside it) equals, as data (json, toml) or byte
for byte (text), the file Nix generates.

Usage: rust-fixtures.py <fixtures.json written by default.nix beside it: [{path, format, committed, generated}]>
"""

import json
import sys
import tomllib
from pathlib import Path


def load(path, fmt):
    """A fixture as data (json, toml), or its bytes (text: a generated document)."""
    with open(path, "rb") as f:
        if fmt == "json":
            return json.load(f)
        if fmt == "toml":
            return tomllib.load(f)
        return f.read()


stale = []
for f in json.loads(Path(sys.argv[1]).read_text()):
    if load(f["committed"], f["format"]) == load(f["generated"], f["format"]):
        print(f"ok   {f['path']}")
    else:
        print(f"FAIL {f['path']} differs from what Nix generates")
        stale.append(f["path"])
if stale:
    print("Regenerate with: nix run .#update-fixtures (from the repository root), then commit.")
    sys.exit(1)
