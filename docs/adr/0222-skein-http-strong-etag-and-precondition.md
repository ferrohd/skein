# ADR-222 `skein-http`: one `StrongETag` and one `Precondition` for the daemons' conditional requests

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-214 items 2–4 and its vetting (the types over `headers`, and what `headers`
  checks) and ADR-207 (its conditional POST includes `If-None-Match: *`); adds a crate to 07 §6.3
- **Issue / PR:** the strict review of PR #885; #658 (S3.01l), #659, S3.01w; closes #835's question

## Decision
Owner decision of 2027-01-01, after the strict review of #885; items 2, 3 and 5 as its re-review sharpened them.
1. **A small pure crate, `skein-http`:** its dependencies are `skein-common`, `headers`, `http`, `strum` and
   `thiserror`, on its own list in `nix/rust.nix` (`checks.crate-deps`), and it has its own `AGENTS.md`: no async
   runtime, no I/O, no clock. Its consumers are skein-api and skein-runtime.
2. **`StrongETag`, the one strong entity tag:** a checked opaque-tag string, not a wrapper around `headers::ETag`, and
   converted to and from one on demand. Skein's own check: visible ASCII other than `"` (`%x21 / %x23-7E`), so no SP,
   HTAB or obs-text (RFC 9110 §8.8.3, §5.5). It is never weak, never `*`, and gives its tag back. It also owns the
   `ETag` response field: `StrongETag::insert_into(&mut HeaderMap)` writes it, and `StrongETag::from_reply` reads it,
   refusing a repeated, weak or malformed field, so radiod's server and the client take one path.
3. **`Precondition`,** with a private representation over `Option<StrongETag>`:
   - `of` builds it from the current tag, or its absence;
   - `insert_into(&mut HeaderMap)` writes `If-Match: "<tag>"`, or `If-None-Match: *` where there is no tag;
   - `TryFrom<&HeaderMap>` accepts exactly one `If-Match` tag or `If-None-Match: *`, and refuses `If-Match: *`, a
     list, a weak or malformed tag, both fields, and neither; empty list elements are skipped (RFC 9110 §5.6.1.2), so
     `If-Match: , "tag"` is one tag;
   - `passes(current)` takes a `Current { Absent, Tagged(StrongETag), Untagged }`: `If-Match` passes only a `Tagged`
     current with an equal tag, equality being the strong comparison for two strong tags (RFC 9110 §8.8.3.2,
     §13.1.1); `If-None-Match: *` passes only `Absent`, so an existing file without a tag never passes it (§13.1.2).
     What radiod does with an `Untagged` file is S3.01w's to decide.

   Its errors, and `StrongETag`'s, have `…Kind` enums (ADR-216).
4. **skein-api:** its `Revision` narrows to skein-config's digest, 64 lowercase hex digits (PR #844), and converts to
   and from `StrongETag`; `State::precondition()` builds a request's `Precondition` from the state.
5. **skein-runtime:** a conditional request carries a `Precondition`, so a client sends `If-Match` or
   `If-None-Match: *` and nothing else (#835). **A POST carrying any `Precondition`, `If-None-Match: *` included, is
   ADR-207's conditional POST, and is retried as ADR-207 says** (after a timeout or `EAGAIN`, as after a connection
   closed before its reply): a repeat with `If-Match` gets 412 once the revision moved, and one with
   `If-None-Match: *` gets 412 once the file exists. `Reply::etag()` reads the reply's `ETag` through
   `StrongETag::from_reply` when it is asked for, so a malformed one never fails a 2xx exchange.
6. **`headers` stays underneath:** ADR-214 items 1, 4 and 5, its four `deny.toml` skips and #847 stand.

## Why
- **What #885's review found in headers 0.4.2,** checked in its source, reported upstream as hyperium/headers#251
  (https://github.com/hyperium/headers/issues/251), which #909 tracks:
  - `ETag` refuses only `"` in the opaque tag (`src/util/entity.rs:210-221`). It accepts SP and HTAB, which
    `HeaderValue` allows, in release builds, and its `debug_assert!` panics on them in debug builds (`:217`): the
    same field from a peer passes one build and crashes the other.
  - `If-Match` and `If-None-Match` keep any comma-separated text (`:250-260`) and skip what does not parse only when
    they compare (`:243-245`): `If-Match: junk` decodes, and a list passes where radiod expects one tag.
  - `ETag` has no accessor for its opaque tag: `EntityTag::tag` is crate-private (`:50-61`), and `ETag` offers
    `is_weak` alone (`src/common/etag.rs:48-51`).
- **One type in one place:** skein-api and skein-runtime both need these types, and neither can hold them for the
  other: skein-api's list has no async runtime, and skein-runtime does not depend on skein-api, which would bring the
  passphrase's crate into client-only binaries (ADR-198 item 5). That is AGENTS.md's second consumer.
- **A reply's `ETag` is a hint for the next request:** a bad one should cost that request, not the reply it came with.

## Rejected alternatives
- **`headers`' types alone** (ADR-214 items 2–3): the three findings above.
- **The types in skein-api or in skein-runtime:** the other consumer cannot depend on it.
- **A public enum of `headers`' `IfMatch` and `IfNoneMatch`** (#885's first `Precondition`): it carries their lists
  and their junk.
- **Own parsing without `headers`:** it still writes and reads the fields on the header map; our check adds only the
  characters.

## Consequences
- skein-http: the crate, its list and `AGENTS.md`; a property test of `StrongETag` and of `Precondition` through a
  `HeaderMap`, and a table of the refusals.
- skein-api (#885): the narrowed `Revision`, its `StrongETag` conversions and `State::precondition()`; its list names
  skein-http, and `headers` only if it still names one of its types.
- skein-runtime (#829): `Precondition` on the conditional request, `Reply::etag()` through `StrongETag::from_reply`;
  #835 closes with it.
- radiod: `/state` writes its `ETag` with `StrongETag::insert_into` (S3.01m); `POST /apply` reads its `Precondition`
  with `TryFrom<&HeaderMap>` and checks `passes` against the current file, absent, tagged or untagged (S3.01w, which
  decides the untagged case).
- #909 tracks the upstream issue (hyperium/headers#251) until a release fixes the findings or skein-http's own check
  goes.
- AGENTS.md's list of crates with dependency lists; 07 §6.2, §6.3 and §7.6; 12 §5 S3.01w. ADR-214 and ADR-207
  marked.
