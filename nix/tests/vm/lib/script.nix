# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The test script of a NixOS VM test from a .py file (AGENTS.md: Python lives in .py files). The Nix
# values the script needs (store paths, versions, flags) arrive as the dict `params`, defined in
# front of the file's code, so the file stays plain Python for ruff and editors (nix/tests/vm/ruff.toml
# declares `params` and the driver's globals). The test driver still lints and type-checks the
# whole script.
file: params:
''
  params = __import__("json").loads(${builtins.toJSON (builtins.toJSON params)})
''
+ builtins.readFile file
