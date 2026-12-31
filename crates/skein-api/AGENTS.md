# skein-api

The bodies of the daemons' Unix-socket HTTP APIs, pinned by golden JSON (ADR-177): a pure library of wire types.

## Must not
- No tokio or other async runtime, no sockets, files, threads or clock, no HTTP crate: the server and the client
  are skein-runtime's (S3.01l). Its dependencies are its list in `nix/rust.nix` (`checks.crate-deps`).
- No domain logic: a body carries what a daemon decided, it decides nothing.
- No conversion from the validator's types, and the library names none of them (skein-common's `config` module,
  skein-config after the split; S3.16j, #729): a server converts with free functions in its shell, ADR-190 amending
  ADR-177 item 2. Until radiod's shell takes them (S3.01m), radiod's live in the integration tests
  (`tests/convert/`), which reach the validator through skein-common and, after the split, a dev-dependency on
  skein-config; never an optional or `test-util` dependency, which would put it into this crate's closure.
- No dependency on a daemon's core or shell (ADR-175 items 7 and 8): a shell converts its core's types into these
  bodies. A core's labels travel as `Label`, the text of its `kind()`.
- No secret in any type (ADR-182 item 3, AGENTS.md *Secrets*): the passphrase goes by `PUT /passphrase` as raw bytes,
  and `POST /apply`'s draft as TOML text, so neither has a body type.
- No `Serialize` added to skein-common: a body writes skein-common's enums as their text forms (`crate::text`).

## Invariants
- One module per daemon (`radiod`, later `gossipd`, …); one format per image (ADR-177 item 4), so no versions and no
  compatibility: every body object refuses an unknown key (`deny_unknown_fields`), and every key is required, an
  optional value being `null` (`crate::nullable`, `crate::text::nullable`). The one key that depends on another is a
  band's `missing`: there for `not-provisioned` and only for it, never `null`.
- A closed set of labels is an enum with strum text forms (ADR-094) whose texts are the labels the validator's
  `kind()` gives (`DownKind`, `ConfigErrorKind`), or its names (`MissingItem`, `CheckId`, the checks as 05 §4 names
  them); `src/` pins the texts and `tests/convert/tests.rs` each mirror to the validator's, for every variant.
- A shape serde's derive would accept but no server sends goes through a private type in `raw.rs` and `TryFrom`
  (`BandState`: a check that is not its reason's is refused, and so are missing items on any reason but
  `not-provisioned`); in Rust such data is an enum variant's (`DownReason::NotProvisioned(MissingItems)`).
- A missing item says only which item is missing, never anything of the passphrase's content.
- Every body and case has a golden JSON file in `tests/golden/<daemon>/`, exposed by `fixtures` (feature `test-util`)
  to the servers' and the clients' tests; `tests/<daemon>.rs` writes each value as its file and reads it back, and
  refuses each file with a key removed or added, at every level.
