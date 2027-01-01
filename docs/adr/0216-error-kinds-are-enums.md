# ADR-216 Error kinds are enums with a text form

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-094 item 4 (error labels as a `&'static str` match)
- **Issue / PR:** the strict reviews of #829 and #833; first applied by #846 (S3.01l)

## Decision
Owner decision of 2027-01-01.
1. **Every error that reaches logs or metrics has a `…Kind` enum** with a text form, as ADR-094 items 1–2 derive one:
   strum's `Display`, `EnumString`, `IntoStaticStr` and `VariantArray`, an explicit `to_string` per variant, and a
   round-trip test with `assert_text_forms`. An error with data takes its strum `EnumDiscriminants` as the kind.
2. **`kind()` is an exhaustive `match` returning the enum,** never a string.
3. **Logs and metrics take the enum:** a counter lists every variant from the start, so each series begins at zero;
   the label is the enum's text form, so none can be misspelt.

AGENTS.md *Errors* says the same.

## Why
- ADR-094 item 4 kept error labels out of strum; with `&'static str` labels a counter learns a kind only when it first
  occurs, a dashboard cannot tell "never happened" from "not yet counted", and a label typed twice can drift.
- A `VariantArray` makes the set of kinds a value code can enumerate, and the exhaustive `match` keeps a new error
  variant from compiling until it has a kind.

## Rejected alternatives
- **Labels as `&'static str`, as ADR-094 item 4 had them:** the problems above.
- **Kinds without text forms, labelled by `Debug`:** a label that follows a Rust identifier's spelling.

## Consequences
- AGENTS.md *Errors* (in the same PR). The crates move one error at a time, starting with skein-runtime's and
  skein-common's shared `HasKind` (#846); existing `&'static str` kinds follow as their crates are touched.
- ADR-094 marked.
