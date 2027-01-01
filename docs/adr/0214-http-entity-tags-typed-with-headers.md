# ADR-214 HTTP entity tags are typed values of hyperium's `headers` crate **[Amended by ADR-222: items 2–4, skein-http's `StrongETag` and `Precondition`, converted to and from `headers`' types]**

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-177 item 3 (skein-api's dependency list gains `headers`); adds a crate to 07 §6.2.
  ADR-184 names no header handling, so it stands.
- **Issue / PR:** #658 (S3.01l), #659 (S3.01m), S3.01w (radiod `POST /apply`)

## Decision
Owner decision of 2027-01-01. ADR-081 item 4 asks for an ADR: the crate implements part of a wire protocol, HTTP's
conditional request fields.
1. **`ETag`, `If-Match` and `If-None-Match` are typed values** of `headers` 0.4 (`headers::ETag`, `IfMatch`,
   `IfNoneMatch`), read and written through `headers::HeaderMapExt` (`typed_get`, `typed_insert`) on the `http`
   header map, in skein-runtime's server and client and in radiod's `/state` and `/apply`. No handler or client parses
   or formats these fields as strings.
2. **Comparison as RFC 9110 says:** `If-Match` compares strongly (§13.1.1, `IfMatch::precondition_passes`),
   `If-None-Match` weakly (§13.1.2, `IfNoneMatch::precondition_passes`), and `*` is `any()`. radiod's revision is a
   strong tag (ADR-182 item 4).
3. **skein-api's `Revision` converts to and from `headers::ETag`:** a `Revision` becomes a strong tag, and a tag
   becomes a `Revision` only when it is strong; a weak tag is refused with its reason. The conversions are skein-api's,
   so its dependency list gains `headers` (`checks.crate-deps`); it still has no async runtime and no I/O crate.
4. **`headers = "0.4.2"`** in `[workspace.dependencies]`, with no features (its only one is `nightly`). Its types stay
   in skein-api, skein-runtime and the shells.
5. **Its four duplicate versions are accepted** (owner decision of 2027-01-01): `deny.toml` skips `block-buffer` 0.10,
   `cpufeatures` 0.2, `crypto-common` 0.1 and `digest` 0.10, each with its reason (headers' `sha1 = "0.10"`, this
   ADR). #847 removes them once headers moves to sha1 0.11.

## Why
- **The fields have a grammar with traps:** a quoted opaque tag, a `W/` weakness prefix, lists and `*` in the
  conditional fields, and two comparison functions (RFC 9110 §8.8.3, §13.1.1–§13.1.2). headers implements the
  encoding and both comparisons: strong equality requires neither tag weak, weak equality compares the opaque tags
  alone (`src/util/entity.rs:68-85`). Its tests are in that file's `mod tests` and in `src/common/if_match.rs` and
  `if_none_match.rs`; those of `src/common/etag.rs` are commented out.
- **Invalid states unrepresentable, with a type of our own on top:** headers alone lets a value that is not a strict
  entity tag through (*Correctness*, below), so ADR-222 puts skein-http's `StrongETag` and `Precondition` in front of
  it.
- **Vetting** (ADR-081 item 2; crates.io, the source and a scratch workspace on main and on PR #829, 2027-01-01):
  - **Fit:** `ETag` parses with `FromStr` and tells weak from strong (`is_weak`); `IfMatch` and `IfNoneMatch` give
    `precondition_passes(&ETag)` and `any()`; `HeaderMapExt` reads and writes them on a server's request and a
    client's response alike. `ETag` has no accessor for its opaque tag (`EntityTag::tag` is crate-private,
    `src/util/entity.rs:50-61`), so a tag reads back into a `Revision` only through its encoded field.
  - **Correctness** (the strict review of #885): `ETag` refuses only `"` in the opaque tag (`:210-221`), so it accepts
    SP and HTAB in release builds and panics on them in debug builds (`debug_assert!`, `:217`); `If-Match` and
    `If-None-Match` keep any comma-separated text (`:250-260`), so `If-Match: junk` decodes. ADR-222 checks both
    itself; they are reported upstream as hyperium/headers#251, tracked by #909.
  - **Guarantees:** the 0.4 line since 0.4.0 (2023-11-24), 0.4.2 on 2026-09-24; semver; minimum Rust 1.57.
  - **Our rules:** no async code and no I/O; its types stay behind our boundary.
  - **Health:** hyperium's, published by hyper's maintainer; MIT; 199 M downloads; `cargo deny check licenses sources
    advisories` passes (the advisory database of 2027-01-01). Its one `unsafe` is a `from_utf8_unchecked` on a value
    it has already checked (`src/util/value_string.rs:48`).
  - **Cost:** on main it adds 13 packages to `Cargo.lock`: `http`, `base64`, `headers`, `headers-core`, `httpdate`,
    `mime`, `sha1` 0.10, and through `sha1` RustCrypto's previous generation (`digest` 0.10, `block-buffer` 0.10,
    `crypto-common` 0.1, `generic-array` 0.14, `cpufeatures` 0.2) with `version_check`. On S3.01l's tree (PR #829),
    whose axum and hyper bring `http`, `bytes`, `mime` and `httpdate`, it adds 10 (289 → 299). skein-api's normal tree
    grows from 45 to 58 crates, none of them tokio.
  - **The duplicates:** `sha1` serves only `Sec-WebSocket-Accept` (`src/common/sec_websocket_accept.rs:5`), and its
    `digest` 0.10 sits beside the workspace's 0.11 (sha2 0.11): `block-buffer`, `cpufeatures`, `crypto-common` and
    `digest` twice, which `multiple-versions = "deny"` refuses. headers' master still asks for `sha1 = "0.10"`, though
    sha1 0.11 is out.

## Rejected alternatives
- **Own parsing** of the three fields, with RFC 9110's cases: own code for a wire grammar where a vetted crate fits
  (ADR-081 item 1), with the weakness prefix, lists and both comparisons to get right.
- **axum-extra's `TypedHeader`:** another crate around the same `headers`, for the server only; `HeaderMapExt` serves
  the server and the client.
- **Strings, as skein-api's `EntityTag` display helper wrote them** (removed by #885): every client parses `ETag` by
  hand, and a weak tag can pass as strong.
- **Waiting for headers to take sha1 0.11:** it would hold S3.01l and S3.01w; the skips go with the update.

## Consequences
- `[workspace.dependencies]`: `headers`; `deny.toml`: item 5's four skips, in the PR that adds the crate; #847 tracks
  their removal.
- skein-api: `headers` on its list (`nix/rust.nix`); `Revision` to and from `headers::ETag`, tested with a strong tag
  and a refused weak one.
- skein-runtime (S3.01l, #658): `headers` on its list; the client hands back a reply's `ETag` as `headers::ETag`, not
  as text.
- radiod: `/state`'s `ETag` (S3.01m) and `/apply`'s `If-Match` and `If-None-Match` (S3.01w) as typed values.
- 07 §6.2 and §7.6. ADR-177 marked.
