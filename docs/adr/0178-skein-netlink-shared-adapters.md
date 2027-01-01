# ADR-178 `skein-netlink`: the shared netlink adapters, on rust-netlink **[Amended by ADR-190: item 4, the `radio` module also holds `TxLevel`, `Regdomain` and `ProfileName`; ADR-212: item 5, `strum` on the list]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** decides ADR-114's deferred "Linux adapters now"; amends ADR-093's consequences (where the
  code lives), ADR-111 item 2 (batman-adv's module) and ADR-075 item 1 (skein-common's `radio` module); corrects
  ADR-048's reuse table, 07 §6.1/§6.2 and 03 §3 (rust-netlink, not `neli`)
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01d (decision), S3.02a–S3.02d (implementation)

## Decision
Owner decisions of 2026-12-30.
1. **A new crate, `skein-netlink`** (layer 2), holds Skein's netlink requests and their parsing, moved from skein-sim's
   testbed: the generic netlink codec (`Family`, `Message<F>`, the attribute helpers, `dump`, `acknowledged`,
   `Reader`, `ReplyError`); nl80211 (`card_max`, interfaces, stations); batman-adv (originators, neighbours, the
   translation table); the rtnetlink helpers (`refused`, `gone`); one `Connection` (the handle and its connection
   task, aborted on drop, acknowledgements forwarded on request); an error with `kind()`. radiod adds its requests
   (S3.02 nl80211, S3.07 batman-adv, S3.08 rtnetlink); linkd reads with it (S4.07).
2. **Stays in the simulator:** hwsim (`NEW_RADIO`, the radios destroyed with their socket, debugfs radar), the
   namespaces, the EUD links, the CSV rows.
3. **rust-netlink, not `neli`** (ADR-093 item 6; ADR-168: pinned exactly, the stack moves together).
4. **Shared vocabulary in skein-common's new `radio` module:** `Band`, `PerBand`, `Mounting`, `Khz` and the channel
   types, out of `regulatory`; `Width`, `Signal`, `Bitrate`, `Throughput` (without the simulator's CSV formatting) and
   the peer link state (from skein-sim-model's `records::PeerLink`); the 04 §9 groups and ports that gossipd, pttd and
   cotd need, from skein-sim. Pure cores take these; skein-netlink converts into them.
5. **Its dependency list:** `netlink-packet-core`, `netlink-packet-generic`, `genetlink`, `wl-nl80211`, `rtnetlink`,
   `futures`, `tokio`, `tokio-util`, `thiserror`, `tracing`, `nix` (the errno values, already in the graph through
   rtnetlink), `skein-common`; the optional dependencies its `test-util` feature turns on are on the list too.
6. **Tests:** the recorded bytes and transcripts move with their tests; the recorded-test helpers and the byte-mutation
   strategy sit behind `test-util`. Port traits stay with their consumers (ADR-175 item 6).

## Why
- The second consumer arrives with S3.02 (ADR-114: "decided then"), the third with S4.07.
- ≈ 1.3k production and 1.2k test lines, already pure under thin I/O (review of 2026-12-30).
- radiod must not link the simulator: skein-sim's normal dependency tree is 141 packages, zbus, rustls and plotters
  among them.
- One crate, not one per family: the families share the codec, the connection, the error and ADR-168's lock-step pins.

## Rejected alternatives
- **A crate per netlink family:** one helper per crate (ADR-075), with the shared codec in a fourth.
- **`neli`:** rejected by ADR-093; a second stack beside rust-netlink.
- **radiod on skein-sim's library:** the testbed's whole stack in a node daemon.
- **A pure codec crate and an async client crate:** no core needs raw messages (they take the `radio` vocabulary);
  revisit if one does.
- **The systemd client in it:** S3.04a (ADR-186, reserved) decides whether radiod uses D-Bus at all.

## Consequences
- S3.02a–S3.02d (seal, move, narrow); ADR-093, ADR-111, ADR-114 and ADR-075 marked; 07 §6.1/§6.2/§6.3 and 03 §3
  corrected (the S3.02 row already names rust-netlink, #640); `checks.header-numbers` keeps checking the moved
  constants (it reads every `.rs` under `crates/`); skein-sim's `PortError` wraps the crate's error.
