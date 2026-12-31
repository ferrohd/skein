# skein-api

The bodies of the daemons' Unix-socket HTTP APIs, pinned by golden JSON (ADR-177): a pure library of wire types.

## Must not
- No tokio or other async runtime, no sockets, files, threads or clock, no HTTP crate: the server and the client
  are skein-runtime's (S3.01l). Its dependencies are its list in `nix/rust.nix` (`checks.crate-deps`).
- No domain logic: a body carries what a daemon decided, it decides nothing. The conversions from the domain's types
  (`From<&config::Assessment>`, `From<&config::DownReason>`, …) only map them onto their wire form; they live here,
  next to the bodies (ADR-198).
- No copy of a domain enum (ADR-198): a closed set a body carries is the domain's own enum, the validator's or a
  core's, written by its text form. skein-api may depend on a daemon's core, never on a shell; no core depends on
  skein-api.
- No secret in any type (ADR-182 item 3, AGENTS.md *Secrets*): the passphrase goes by `PUT /passphrase` as raw bytes,
  and `POST /apply`'s draft as TOML text, so neither has a body type.
- No `Serialize` added to a domain crate: a body writes the domain's enums, skein-common's and the validator's, as
  their text forms (`crate::text`).

## Invariants
- One module per daemon (`radiod`, later `gossipd`, …); one format per image (ADR-177 item 4), so no versions and no
  compatibility: every body object refuses an unknown key (`deny_unknown_fields`), and every key is required, an
  optional value being `null` (`crate::nullable`, `crate::text::nullable`). The one key that depends on another is a
  band's `missing`: there for `not-provisioned` and only for it, never `null`.
- A closed set a body carries is the domain's own enum (ADR-198): the validator's `CheckId`, `DownReasonKind`,
  `MissingItemKind` and `ConfigErrorKind`, written and read by their text forms (`crate::text`). skein-api defines no
  copy of one; the domain's tests pin the texts, and the golden JSON pins them on the wire.
- A shape serde's derive would accept but no server sends goes through a private type in `raw.rs` and `TryFrom`
  (`BandState`: a check that is not its reason's is refused, and so are missing items on any reason but
  `not-provisioned`); in Rust a band down is a `Down` whose private fields only its constructors set (`Down::new`
  refuses `not-provisioned`, `Down::not_provisioned` takes the items, `From<&config::DownReason>`).
- A missing item says only which item is missing, never anything of the passphrase's content.
- Every body and case has a golden JSON file in `tests/golden/<daemon>/`, exposed by `fixtures` (feature `test-util`)
  to the servers' and the clients' tests; `tests/<daemon>.rs` writes each value as its file and reads it back, and
  refuses each file with a key removed or added, at every level.
