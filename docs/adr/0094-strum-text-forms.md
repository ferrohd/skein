# ADR-094 Text forms of enums derived with strum **[Amended by ADR-216: item 4, error kinds are enums with a text form]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** — (adds `strum` to `skein-common`'s list, ADR-075 item 4, ADR-081 item 5)
- **Issue / PR:** #224

## Decision
Owner decision after the Rust analysis of 2026-12-20: enums with a text form (`AGENTS.md`) derive it with
[strum](https://github.com/Peternator7/strum) 0.28.

1. **The derive.** Such an enum derives `Display`, `EnumString`, `IntoStaticStr` and `VariantArray`. Every variant
   names its text explicitly with `#[strum(to_string = "…")]`; no text comes from strum's generated casing
   (`serialize_all`), which a release could change. Parsing fails with `UnknownName::of::<Self>` (`parse_err_ty`,
   `parse_err_fn`), and the enum implements `name::TextForm` to say what it is in that error (`unknown mounting "x"`).
   An enum read by serde keeps `#[serde(try_from = "String")]` and its `TryFrom<String>`, which calls the derived
   `FromStr`.
2. **The test.** Every enum's round-trip test calls `name::assert_text_forms` with the text of every variant in
   `VARIANTS` order: the texts are pinned, `Display` and `IntoStaticStr` agree, and each text parses back. With the
   test's exhaustive `match` on the variant's position, a new variant fails the test until its text is listed.
3. **Where.** `skein-common`: `Band`, `Mounting`, `ProfileName`, `Regdb`, `ChannelSelection`, `ChanSeqAlgorithm`,
   `config::Section`, `tx_power::Limit`; `MacRole` derives `VariantArray` only (its table is the MAC suffix). The hand
   written `ALL`, `as_str`, `FromStr` and `Display` and the helper `parse_name` are gone.
4. **Not for `kind()`.** Error labels (`fn kind(&self) -> &'static str`) stay an exhaustive `match`.
5. **`skein-common` dependency.** `strum` (feature `derive`) joins `skein-common`'s list in `nix/rust.nix`. It is a
   compile-time derive, pure and synchronous (ADR-075).

## Why
- `AGENTS.md` asks for one list of variants driving parsing and printing. Written by hand, that was `ALL`, `as_str`,
  `FromStr`, `TryFrom<String>` and `Display` per enum, about 40 lines each, and S3 and later add many such enums
  (event kinds, check IDs, metric labels). ADR-081 prefers a vetted crate to own code.
- strum does exactly this job, and only the texts we write reach the output. Vetting (ADR-081 item 2): MIT, maintained
  (0.28.0 of 2026-02), very widely used; it adds `strum`, `strum_macros` and `heck` to `Cargo.lock` (`syn` 2 was already
  there); no `unsafe`; `cargo deny` passes. Our cases: every text of every enum is pinned by the round-trip tests, and
  the profile data and `node.toml` fixtures (`checks.rust-fixtures`) parse unchanged.
- The ADR is required by ADR-081 item 4: the regulatory parser (`Mounting` feeds A1 and A4, `ProfileName`, `Regdb`) is a
  risk:high path, and `chan-seq-v1` is a value announced in gossip.
- `kind()` stays a `match`: with `IntoStaticStr`, a variant without its attribute would silently get its identifier as
  its label, where the exhaustive `match` makes a new variant fail to compile (`AGENTS.md`, exhaustive matches).
  Errors carry data, so there is no `VariantArray` and no test that pins every label.
- strum's `const_into_str` is not used: it generates an undocumented public method, which `missing_docs` rejects, and
  no code needs the text in a `const` context.

## Rejected alternatives
- **Keep the hand-written forms:** the code ADR-081 asks to replace, repeated for every new enum.
- **A local `macro_rules!`:** own code where a vetted crate does the job (ADR-081 item 1).
- **serde's `rename` per variant for parsing:** a second list next to `Display`, and serde's error instead of
  `UnknownName`.
- **strum for `kind()`:** see above.

## Consequences
- `AGENTS.md` (*Enums with a text form*) names the derive and the test helper.
- `skein-common` and `skein-sim` depend on `strum`; code that iterates an enum's variants uses `VARIANTS`
  (`strum::VariantArray`).
- New enums with a text form follow item 1, and their round-trip test follows item 2.
