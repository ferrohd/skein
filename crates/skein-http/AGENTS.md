# skein-http

HTTP's strong entity tags and conditional request fields as Skein's daemons send and check them (ADR-214, ADR-222):
`StrongETag`, a reply's `ETag` (`insert_into`, `from_reply`), and `POST /apply`'s `Precondition`, over `headers` 0.4
and `http`'s `HeaderMap`. skein-api converts its `Revision` to and from a `StrongETag`; radiod's `/state`,
skein-runtime's client and `/apply` read and write the fields through it alone. The root `AGENTS.md` applies; this
file adds to it.

- **Not here:** no async runtime, sockets, files, threads or clock; no server or client (skein-runtime's); no body
  type (skein-api's). Its dependencies are its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`):
  `headers`, `http`, `skein-common`, `strum`, `thiserror`.
- **Our own opaque-tag check:** a `StrongETag`'s opaque-tag is `%x21 / %x23-7E` (RFC 9110 §8.8.3), no SP, HTAB or
  obs-text (§5.5), checked here on the bytes, as headers 0.4.2 takes SP and HTAB in release builds and panics on them
  in debug builds (`util/entity.rs:217`), and has no accessor for a tag (hyperium/headers#251, tracked here as
  #909). headers parses a field only once this crate has refused every SP and HTAB in it.
- **One precondition, never a guess:** a request carries exactly one `If-Match` with one strong tag, or
  `If-None-Match: *`, empty list elements ignored (RFC 9110 §5.6.1.2); `*` in `If-Match`, lists, weak or malformed
  tags, both fields and neither are refused, each with its kind. `Precondition::passes` takes the file as `Current`,
  absent, tagged or untagged: `If-Match` passes for its tag alone, by equality (§13.1.1), and `If-None-Match: *` for
  no file alone, an untagged one included (§13.1.2).
- **Tests:** a property over arbitrary `If-Match` bytes holds the parse to the grammar; `testing` (feature
  `test-util`, dev-dependencies only) gives other crates' tests a `tag` and a `request`.
- **Errors:** `thiserror` enums, each with a strum `…Kind` that `HasKind::kind()` returns (ADR-216).
