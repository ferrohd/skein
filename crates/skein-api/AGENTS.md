# skein-api

The bodies of the daemons' Unix-socket HTTP APIs, pinned by golden JSON (ADR-177): a pure library of wire types.

## Must not
- No tokio or other async runtime, no sockets, files, threads or clock, and no HTTP crate but skein-http, whose
  `StrongETag` the revision converts to and from and whose `Precondition` a state gives (ADR-222): the server and
  the client are skein-runtime's (S3.01l). Its dependencies are its list in `nix/pkgs/rust/allowed-deps.nix`
  (`checks.crate-deps`).
- No domain logic: a body carries what a daemon decided, it decides nothing. The conversions from the domain's types
  (`From<&config::Assessment>`, `From<&config::DownReason>`, `From<&skein_radio_core::BandAction<P>>`,
  `TryFrom<(&Outcome, &skein_radio_core::Status)>`, …) only map them onto their wire form, each an exhaustive match;
  they live here, next to the bodies (ADR-198).
- No copy of a domain enum (ADR-198): a closed set a body carries is the domain's own enum, the validator's or a
  core's, written by its text form. skein-api may depend on a daemon's core, never on a shell; no core depends on
  skein-api.
- No secret in any type (ADR-182 item 3, AGENTS.md *Secrets*): the passphrase goes by `PUT /passphrase` as raw bytes,
  and `POST /apply`'s draft as TOML text, so neither has a body type.
- No `Serialize` added to a domain crate: a body writes the domain's enums, skein-common's, the validator's and the
  cores', as their text forms (`crate::text`).

## Invariants
- One module per daemon (`radiod`, later `gossipd`, …); one format per image (ADR-177 item 4), so no versions and no
  compatibility: every body object refuses an unknown key (`deny_unknown_fields`), and every key is required, an
  optional value being `null` (`crate::nullable`, `crate::text::nullable`). The one key that depends on another is a
  band's `missing`: there for `not-provisioned` and only for it, never `null`.
- A closed set a body carries is the domain's own enum (ADR-198): the validator's `CheckId`, `DownReasonKind`,
  `MissingItemKind` and `ConfigErrorKind`, and skein-radio-core's `OutcomeKind`, `SettledKind`, `BandActionKind` and
  its reasons' kinds, written and read by their text forms (`crate::text`). skein-api defines no copy of one; the
  domain's tests pin the texts, and the golden JSON pins them on the wire. A body enum whose variants follow the
  domain's (`BandState`, `BandSteps`, `Action`) is the body's shape: it pairs each variant with what the JSON carries
  of it, and takes its texts from the domain's kinds.
- A shape serde's derive would accept but no server sends goes through a private type in `raw.rs` and `TryFrom`
  (`BandState`: a check that is not its reason's is refused, and so are missing items on any reason but
  `not-provisioned`); in Rust a band down is a `Down` whose private fields only its constructors set (`Down::new`
  refuses `not-provisioned`, `Down::not_provisioned` takes the items, `From<&config::DownReason>`). `/state`'s
  `LastPlan` is made by `LastPlan::new`, which refuses an outcome that is no plan's and one its bands contradict, or
  from the core by its `TryFrom`, which also refuses a core with no plan yet and an outcome naming other bands than
  those that act. A band's `Actions` are at least one, each kind once, in the order the shell runs them
  (`BandActionKind::VARIANTS`, the core's `in_order`); an `Action`'s reason is one of its action's. The rules between
  actions (`after-stop` follows a stop) stay the core's and are not checked here.
- A missing item says only which item is missing, never anything of the passphrase's content.
- Every body and case has a golden JSON file in `tests/golden/<daemon>/`, exposed by `fixtures` (feature `test-util`)
  to the servers' and the clients' tests; `tests/<daemon>.rs` writes each value as its file and reads it back, and
  refuses each file with a key removed or added, at every level. A value a core decides comes from a run of that
  core, driven through its public API as its shell drives it (radiod's `/state` plans), never written by hand.
