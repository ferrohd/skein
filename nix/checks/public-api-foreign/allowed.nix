# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# The foreign types and traits each crate's public API may name (checks.public-api-foreign, #976), each with its
# reason. An entry is a foreign path as rustdoc's JSON names it, where the type is defined (`type`), and the items it
# is allowed at (`items`: a public path without the crate; a variant's fields by the variant; a trait impl whole,
# `impl From for NetlinkError`), or every item when it has none. An entry that allows nothing fails the check.
# `allowed` is the default features' list; `features.<set>` what a feature set (`cargo --features <set>`) adds to it.
# Every other library crate joins with its list (#1021).
{
  skein-netlink = {
    allowed = [
      {
        type = "rtnetlink::errors::Error";
        items = [ "impl From for NetlinkError" ];
        reason = "rtnetlink's errors become a NetlinkError, so a caller writes `?`; the impl converts and cannot be matched on";
      }
      {
        type = "wl_nl80211::error::Nl80211Error";
        items = [ "impl From for NetlinkError" ];
        reason = "wl-nl80211's errors become a NetlinkError, as rtnetlink's do";
      }
      {
        type = "rtnetlink::handle::Handle";
        items = [ "Connection::handle" ];
        reason = "rtnetlink's handle, for the EUD links skein-sim makes itself (ADR-178 item 2), until #975 decides";
      }
      {
        type = "tokio::runtime::handle::Handle";
        items = [ "Opened::open" ];
        reason = "the runtime a socket registers with, tokio being the workspace's base stack (ADR-081)";
      }
      {
        type = "nix::errno::consts::Errno";
        items = [
          "GONE"
          "NetlinkError::Refused"
          "batman::INACTIVE"
        ];
        reason = "the kernel's refusals are errnos, read once into named constants";
      }
      {
        type = "strum::IntoDiscriminant";
        reason = "strum's EnumDiscriminants: every error's kind is its discriminant (ADR-216)";
      }
      {
        type = "strum::VariantArray";
        reason = "strum's derive of a closed set's variants: every kind and label lists them (ADR-094, ADR-216)";
      }
    ];
    features.test-util = [
      {
        type = "rtnetlink::handle::Handle";
        items = [ "Connection::stand_in" ];
        reason = "a connection of a test's own handle and task, for the tests that watch it end";
      }
      {
        type = "proptest::strategy::traits::Strategy";
        items = [ "testing::changed" ];
        reason = "a reply's bytes changed, as a proptest strategy, for other crates' property tests";
      }
    ];
  };
}
