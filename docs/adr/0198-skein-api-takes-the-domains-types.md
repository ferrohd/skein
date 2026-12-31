# ADR-198 skein-api takes the domain's types as its source of truth: it depends on the domain crates and converts from them

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-175 items 7–8 (where wire types meet a core; the dependency direction), ADR-177
  items 2–3 (wire types; its dependencies), ADR-190 items 7 and 9 (skein-api's dependencies; who links the
  passphrase's crate)
- **Issue / PR:** #729 (S3.16j), replacing PR #734's approach; #705 (S3.01q)

## Decision
Owner decision of 2026-12-31.
1. **The domain is the source of truth:** a closed set an API body carries is the domain's own enum: the checks of 05
   §4 (`CheckId`), the kinds of the validator's down reasons, missing items and configuration errors, and
   skein-radio-core's actions and reasons in `/state`. skein-api defines no copy of one, and no test compares copies.
   A body writes and reads such an enum by its text form (`crate::text`), so the domain gains no serde derive.
2. **skein-api depends on the domain crates:** skein-common, the validator (skein-common's `config` until S3.16f, then
   skein-config) and skein-radio-core. The conversions from their types into the bodies are `From` impls in
   skein-api, next to the bodies and tested with their golden JSON.
3. **The bodies keep their own shape:** each is a wire type whose JSON the golden files pin (ADR-177 item 4); what it
   holds of the domain is the domain's enums and values, never a mirror.
4. **The direction stays one way:** skein-api → a daemon's core → skein-common. No core depends on skein-api, and no
   core gains a serde derive or a wire concern.
5. **One crate, no feature per daemon:** every client of any daemon's API compiles every domain crate skein-api
   depends on; ADR-190 item 9's check lists every binary that uses skein-api among those that may contain
   skein-passphrase.

## Why
- **One definition per closed set:** a variant added to the domain reaches the wire without a second edit, and no
  copy can drift from it; the golden JSON still pins the bytes, so a change of a text form shows in review.
- **One place for the conversions:** every server and client uses the same `From` impls, tested once against the
  golden files, instead of a copy per shell.
- **Simplicity over dependency weight,** the owner's choice: a lighter skein-api (ADR-190 item 7) cost two definitions
  of every set and a mirror test for each.

## Rejected alternatives
- **Wire copies with tests comparing them to the domain's** (ADR-190 item 7, PR #734): two definitions of every set.
- **The closed sets moved down into skein-common:** the validator's and radio-core's vocabularies would leave the
  crates that decide them.
- **A cargo feature per daemon module:** fewer crates per client, more to maintain.

## Consequences
- An edit to the validator or to skein-radio-core rebuilds skein-api and every API client (the dashboard, skeinctl,
  later the other daemons); ADR-190's lighter trees do not reach API clients.
- skein-api's dependency list in `nix/rust.nix` gains skein-radio-core with S3.01q and skein-config with S3.16f; its
  `AGENTS.md` follows.
- S3.16j (#729) retires the mirrors instead (PR #734 closed unmerged); S3.01q (#705) carries radio-core's own enums;
  S3.01m (#659) uses skein-api's conversions; S3.16i (#728)'s check lists the API's clients.
- ADR-175, ADR-177 and ADR-190 marked.
