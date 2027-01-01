# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Pretty-prints a JSON file for the committed Rust fixtures (fixtures.nix beside it): 2-space indent, sorted keys.

Usage: pretty-json.py <file.json>  (writes to stdout)
"""

import json
import sys
from pathlib import Path

print(json.dumps(json.loads(Path(sys.argv[1]).read_text()), indent=2, sort_keys=True))
