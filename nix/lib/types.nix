# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Option types shared by the skein modules (ADR-085 item 3): an invalid value fails evaluation
# instead of reaching the node.
{ lib }:
let
  inherit (lib) types;
in
{
  # A Linux network interface name as the kernel accepts it (dev_valid_name, net/core/dev.c): 1–15
  # bytes (IFNAMSIZ is 16 with the terminating NUL), not "." or "..", without "/", ":" or whitespace.
  interfaceName =
    types.addCheck (types.strMatching "[^/:[:space:]]{1,15}") (name: name != "." && name != "..")
    // {
      name = "interfaceName";
      description = "Linux network interface name (1–15 bytes; not . or ..; no /, : or whitespace)";
    };
}
