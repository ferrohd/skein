# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The dependencies a crate with a list (allowed-deps.nix) takes for its feature `test-util` alone: test helpers for
# other crates' tests, which no binary compiles (checks.test-util-dev-only). They stay off its list; checks.crate-deps
# (policy.nix, crates.nix's testUtilOnlyFailures) fails one that is not optional, that `test-util` does not turn on, or
# that another feature turns on too (#842).
{
  # #842: what a test's work logs (`testing::logged`), for every crate's tests.
  skein-common = [
    "tracing"
    "tracing-subscriber"
  ];
  # ADR-178 item 6: the recorded replies and the byte mutations (`testing`).
  skein-netlink = [
    "hex"
    "proptest"
  ];
  # The daemons' tests' temporary socket (`testing::TempSocket`, S3.01l).
  skein-runtime = [ "tempfile" ];
}
