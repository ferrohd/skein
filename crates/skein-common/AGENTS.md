# skein-common

The shared types of every Skein crate (07 §6.3, ADR-190 item 1): text forms (`name`), error chains and kinds (`error`),
lists with at least one element (`non_empty`), physical units (`units`), the MTUs (`mtu`), node identity and addressing
(`identity`), the radio vocabulary (`radio`: bands, mounting, profile names, regulatory domains, TX levels, channels and
frequencies, interface indexes and names, what the kernel reports of a link, 04 §9's multicast groups and talkgroups),
and the test constructors of all of them (`testing`).

- **Not here:** no file I/O, hashing, file format or secret (the profile data is skein-profiles', the node settings
  skein-settings', the validator skein-config's, the mesh passphrase skein-passphrase's); no async runtime, HTTP,
  protobuf, netlink, GStreamer or systemd; no threads or clock reads. Code the daemons share (supervision, watchdog,
  Unix-socket HTTP, metrics) is skein-runtime's.
- **Dependencies:** only those on its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`): `serde`,
  `thiserror`, `strum`, `vec1`, `hex`; for `test-util` alone, optional and turned on by nothing else, `tracing` and
  `tracing-subscriber` (`testing::logged`, `test-util-only-deps.nix`). It depends on no Skein crate; every other one may
  depend on it.
- **Modules:** `radio` builds on no module but `name`, `units`, `error`'s `HasKind` and the private `bounded`; the
  profiles, the TX power formula and the node configuration take its types, not it theirs. `identity` may use `radio`
  (the MACs' band).
- **Numbers in a range:** every newtype of a number in a range that leaves out 0 (`Channel24`, `Channel5`,
  `Talkgroup`, `NodeId`) holds a `NonZeroU8`, has its `RANGE` as the one source of its bounds, a `const fn new` and a
  `TryFrom` through it, and checks the range with `bounded::nonzero_in` alone.
- **Constants:** every value from the plan or a standard is a named `const` whose doc comment cites its section (04 §9's
  groups and ports, 05 §4's 40 MHz raster (its conventions, ADR-072), IEEE 802.11-2020 Annex E's channel centres).
- **Tests:** other crates build its values with `testing` (feature `test-util`, dev-dependencies only,
  `checks.test-util-dev-only`) and capture what a test's work logs with `testing::logged`; an API only tests use
  (`testing::freq_range`) lives there, not in the public one.
