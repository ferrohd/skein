# skein-netlink

Skein's netlink requests and their parsing (ADR-178): the generic netlink codec, nl80211's wiphys, interfaces and
stations, batman-adv's dumps, one `Connection` per socket and one `NetlinkError`. skein-sim's testbed uses it now,
radiod (S3.02, S3.07, S3.08) and linkd (S4.07) later.

- **Not here:** no skein-sim or skein-sim-model, no D-Bus (zbus), TLS (rustls) or plotting (plotters): what radiod
  links must not carry the simulator (ADR-178). No hwsim, network namespaces, EUD links or CSV rows: the simulator's
  own netlink stays in skein-sim (item 2). No port trait of a consumer: radiod's, linkd's and skein-sim's ports are
  theirs, implemented for this crate's connections in their crates, with their fakes (ADR-175 item 6). No clock read:
  a caller bounds a request (`tokio::time::timeout`, ADR-192 item 2).
- **Dependencies:** only those on its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`, ADR-178 item 5):
  the rust-netlink stack, pinned exactly and moved together (ADR-168), `nix` for the errnos, `skein-common`; `hex`,
  `proptest` and `tracing-subscriber` only behind `test-util`, which only dev-dependencies turn on
  (`checks.test-util-dev-only`).
- **Replies are parsed where they enter**, once, into skein-common's `radio` types; a dump's replies are read by that
  dump's reader alone (`Dump`, `Replies`), and a reply to another command is an error, not a guess. A generic netlink
  family's commands and attribute types are typed by the family (`Command<F>`, `AttributeType<F>`, `Attribute<F>`),
  so a message of one family takes no other's; a reply that is not what was asked names them by their C names
  (`ReplyError`), the reply's command alone by its number when it is not the one asked.
- **No foreign type in the API:** a connection is of a `Protocol` (`GenericNetlink`, `Rtnetlink`), generic netlink's
  requests go through `GenericHandle`, and a foreign error is only ever a source (`SocketError`, `ExchangeError`,
  `MalformedAttribute`); genetlink's, wl-nl80211's and netlink-packet-core's types stay inside. The public API names
  these foreign types alone, each for its reason: rtnetlink's handle, `Connection<Rtnetlink>::handle()`, for the EUD
  links skein-sim makes itself (ADR-178 item 2), until #975 decides; rtnetlink's and wl-nl80211's errors in the
  `From` conversions, which convert and cannot be matched on; tokio's runtime `Handle` (`Opened::open`), the runtime
  a socket registers with, the workspace's base stack (ADR-081); nix's `Errno`, as refusals are errnos. A panicked
  connection's task is `NetlinkError::Panicked` from `Connection::close`, tokio's `JoinError` only its source, so a
  teardown goes on and reports it (ADR-158 item 1).
  `checks.public-api-foreign` (#976) will enforce the list.
- **Checked access:** production code reads replies and builds requests with checked access (`get`, `split_first_chunk`,
  iterators), never an index that can panic: `#![warn(clippy::indexing_slicing)]` covers the whole crate, `testing`
  included, and only tests index (`allow-indexing-slicing-in-tests`). Every public future is `Send` (`src/tests.rs`).
- **Refusals are errnos, read once:** a refusal a caller acts on is a named constant (`GONE`, `batman::INACTIVE`),
  never a number at the call site.
- **Errors:** every error's kind is its strum `EnumDiscriminants`, one kind per variant, with a text form, and its
  `HasKind::kind()` is strum's conversion (ADR-216): `NetlinkErrorKind`, `BatmanErrorKind`, `ReplyErrorKind`,
  `StationErrorKind`, `NoChannelMaxKind`; no two share a label. A
  refusal keeps the kernel's errno as its source; rtnetlink's and wl-nl80211's errors become a `NetlinkError` through
  `From`, their NACK a `Refused`, so a caller writes `?`. A variant says what failed; a foreign crate's error is only
  ever a source, behind the opaque `SocketError` and `ExchangeError`, so no caller matches on one.
- **Numbers from C headers** (`nl80211.h`, `batman_adv.h`) are constants whose doc comment starts with the C name,
  a typed one's `new` given the name too; `checks.header-numbers` asserts each against the pinned header, and refuses
  a typed number production code makes anywhere else, and a rename, an alias or a function value of `new` that would
  hide one.
- **Test code** sits in `tests.rs` and `testing.rs` (AGENTS.md *Tests*); recorded replies keep the hex
  the kernel sent, with where they were recorded.
