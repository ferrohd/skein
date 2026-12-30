# ADR-168 skein-sim on rust-netlink's 1.0 line: the release candidates now, pinned exactly until 1.0

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** ADR-111 item 2 (the stations go back to wl-nl80211 with #460) and its rejected alternative
  "`netlink-packet-nl80211` 1.0's release candidates"
- **Issue / PR:** #622 (the upgrade); #460 (the stations)

## Decision
Owner decision on #460 (2026-12-30): take rust-netlink's 1.0 release candidates now, pinned exactly until 1.0.
1. **The versions,** in the root `Cargo.toml`'s `[workspace.dependencies]`:
   - `genetlink` `=1.0.0-rc4`, `netlink-packet-generic` `=1.0.0-rc3`, `rtnetlink` `=1.0.0-rc2`, `wl-nl80211`
     `=1.0.0-rc3`;
   - `netlink-packet-core` `1.0.0`, already a release;
   - with them, in `Cargo.lock`: `netlink-packet-nl80211` 1.0.0-rc6, `netlink-proto` 1.0.0-rc4, `netlink-sys`
     1.0.0-rc3, `netlink-packet-route` 1.0.0-rc3;
   - `nix` `0.32.0`, which `rtnetlink` 1.0.0-rc2 needs, so the workspace keeps one version of it.
2. **Pinned exactly** (`=`) while they are release candidates: Cargo's `^1.0.0-rc4` takes any later release candidate,
   and they still change their APIs. So each move to a later one is a change of its own, with its own checks. The
   crates the pinned ones bring are held by `Cargo.lock`. Once each has its 1.0.0, its pin becomes `^1`.
3. **No behaviour change** with the upgrade (#622). Where the new APIs differ:
   - **A connection that ends with an error:** netlink-proto 1.0's connection future returns the error that ended it,
     and has already failed every request still waiting with it. skein-sim logs it once, as netlink-proto 0.14 did
     itself (`ports::run_connection`).
   - **A dump the kernel ends with an error:** netlink-proto 1.0 hands on an end of dump that carries an error, which
     0.14 dropped. skein-sim's own dumps (`genl::dump`) take it as the kernel's refusal, as they take an error before
     the dump. batman-adv ends its dumps with `ENOENT` while the mesh interface has no active primary interface, as
     while its node boots or goes off (`batadv_orig_dump` and the others): those still give no rows, not a failure
     (ADR-111 item 7), as 0.14's empty dump did (`batman::inactive`).
   - **A generic netlink socket that cannot be opened** is genetlink's error, not an `io::Error`
     (`PortError::GenericSocket`).
   - **Error sizes:** `wl_nl80211::Nl80211Error` and `rtnetlink::Error` are 80 bytes each in these releases, 56 and 72
     before, so `PortError` boxes them.
4. **The stations** go back to wl-nl80211 with #460, as ADR-111 item 2 planned: `netlink-packet-nl80211` 1.0.0-rc6
   reads `NL80211_STA_INFO_AIRTIME_LINK_METRIC` as a u32.

## Why
- **The fix is released.** rust-netlink/netlink-packet-nl80211#9, the owner's, was merged on 2026-12-28 (`5c5835b`),
  after 1.0.0-rc5 was tagged: rc5 still reads a u16, rc6 (2026-12-29) a u32. wl-nl80211 1.0.0-rc3 (2026-12-29) is
  the first that requires rc6. wl-nl80211 0.9, the last 0.x release, keeps the bug.
- **ADR-111's first reason no longer holds;** its second, release candidates of the whole netlink stack, does. The
  owner takes it, for the stations' own reader to go (#460, ADR-081: a vetted crate before own code).
- **The whole stack moves together:** skein-sim sends wl-nl80211's messages on its own genetlink socket (ADR-105), so
  wl-nl80211, genetlink and the crates under them must be the same versions; rtnetlink shares netlink-proto and
  netlink-packet-core with them.
- **Pinned exactly:** wl-nl80211's 1.0.0-rc2 and rc3 were both "API clean up" releases. A floating requirement would
  let `cargo update` bring the next such change unasked.

## Rejected alternatives
- **Wait for 1.0.0 of every crate:** the stations' own reader would stay, for a date no one gave.
- **A fork of wl-nl80211 0.9 with the fix:** a git dependency to carry in the Nix build (ADR-111).
- **wl-nl80211 1.0 beside the 0.x stack:** two versions of the netlink crates, and wl-nl80211's messages could not go
  on skein-sim's genetlink socket.
- **Caret requirements on the release candidates:** see *Why*.

## Consequences
- **Code** (#622):
  - `Cargo.toml` and `Cargo.lock`;
  - `testbed::genl`: the `Emitable` and `GenlFamily` impls, attributes parsed with `Vec::<DefaultNla>::parse`,
    errors and the end of a dump read as item 3 says, wl-nl80211's renamed band and frequency attributes;
  - `testbed::genl::reply`: `Reader::value` borrows the attribute's value (`DefaultNla::value`) where 0.9 copied it;
  - `testbed::ports`: `run_connection`, `PortError::GenericSocket`, the boxed `Nl80211` and `Rtnetlink`, and no
    `Reply` (a reply that cannot be read is genetlink's error now);
  - `testbed::links` and `testbed::metrics::netlink`: rtnetlink's link requests by their 1.0 names, the connections
    run through `run_connection`; `metrics::netlink` takes batman-adv's `ENOENT` as no rows (`batman::inactive`).
- **Tests:** unchanged but for the APIs; netlink-packet-core 1.0.0 puts its error's kind before the texts the
  batman-adv tests pin, and a request on a socket whose connection is gone fails with netlink-proto's
  `ConnectionClosed`, no longer rtnetlink's `RequestFailed`.
- **Later:** each move to a later release candidate, and to 1.0.0, is a pull request of its own; #460 swaps the
  stations.
- **Docs:** ADR-111 is marked.
