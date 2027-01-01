# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# A case table as a nix-unit suite (ADR-221 item 4). Each case is { name, expr } with either `expected`, the value
# `expr` must have, or `error`, text the message of the error its evaluation must fail with contains. nix-unit matches
# `error` as a regular expression, so it is escaped here: a case names the words of its error, not a pattern. A case
# that fails for another reason, or does not fail, fails.
{ lib }:
cases:
lib.listToAttrs (
  map (
    case:
    lib.nameValuePair "test ${case.name}" (
      if case ? error then
        {
          inherit (case) expr;
          expectedError.msg = lib.escapeRegex case.error;
        }
      else
        { inherit (case) expr expected; }
    )
  ) cases
)
