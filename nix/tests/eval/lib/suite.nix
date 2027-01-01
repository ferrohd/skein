# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# A case table as a nix-unit suite (ADR-221 item 4). Each case is { name, expr } with either `expected`, the value
# `expr` must have, or `error`, text the message of the error its evaluation must fail with contains: one string, or a
# list of strings it contains in that order (around a store path, say). nix-unit matches `error` as a regular
# expression, so each string is escaped here: a case names the words of its error, not a pattern. A case that fails
# for another reason, or does not fail, fails.
{ lib }:
let
  # Fragments in order, across lines: a failed assertions' list has one line each.
  pattern =
    error:
    lib.concatMapStringsSep "[\\s\\S]*" lib.escapeRegex (if lib.isList error then error else [ error ]);
in
cases:
lib.listToAttrs (
  map (
    case:
    lib.nameValuePair "test ${case.name}" (
      if case ? error then
        {
          inherit (case) expr;
          expectedError.msg = pattern case.error;
        }
      else
        { inherit (case) expr expected; }
    )
  ) cases
)
