# ADR-123 The profile type alone checks the structure; `allowedPairs` has one definition

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-118 (what the profile type checks, what A2 keeps); 05 §4 (Structure, A2, A5)
- **Issue / PR:** #357

## Decision
Owner decisions of 2026-12-24 on #357. `risk:high` (regulatory checks, profile data types).
1. **The width and the selection rule are the profile type's only.** For every profile, the profile type
   (`nix/lib/profile-types.nix`) admits only `widthMHz = 40` on both bands and `channelSelection = "hash(meshId)"` on
   `mesh5`, the rules `skein-common`'s parser applies. A2 no longer checks `mesh5`'s width or its selection rule, and
   A5 no longer checks `mesh24`'s width (`nix/lib/regulatory.nix`). The check IDs, and everything else they check, stay
   as they are.
2. **A profile's `allowedPairs` has one definition.** Its type is wrapped in `types.unique`. A second definition fails
   evaluation, wherever it comes from: a second module, a `mkMerge` inside one definition, or a module added by a
   second declaration of the option. The error names ADR-085 item 4 and this ADR, and lists the file of each
   definition. One definition is checked as before (ADR-118 item 1).
3. **ADR-118 item 2 becomes:** A2 keeps the `etsi` policy only: each pair inside 5470–5725 MHz, DFS with a CAC of at
   least 60 s, and the EIRP limit.

## Why
- A check that repeats a type cannot fail, because the type rejects the value before any check reads it (the regulatory
  eval tests already marked these cases `typeRejected`). With the rule in two places, the places can drift, and they
  had: 05 §4's A2 row did not mention the width that A2 checked.
- `types.addCheck` sees each definition alone. Definitions that Nix merges into one list could repeat a pair that none
  of them repeats. Nix would accept the profile, and `skein-common`, which reads the merged list, would refuse it on
  every node, taking both bands down (ADR-118). The shipped data is one definition (ADR-085 item 4), so no shipped
  value uses this gap.

## Rejected alternatives
- **Keeping the width and selection checks in A2 and A5 as a defence:** they cannot fail while the type holds them, and
  every change of the type would have to change them too.
- **An assertion over the merged list** (the issue's proposal): a second place for a rule of the type, and one that an
  evaluation of the profile type alone, as the regulatory eval tests run it, would skip.
- **A merge function that checks the concatenated list:** own code where nixpkgs' `types.unique` does the job, and it
  would still let the list be spread over several files, against ADR-085 item 4.

## Consequences
- `nix/lib/profile-types.nix`: `allowedPairs` is `types.unique`. `nix/lib/regulatory.nix`: A2 and A5 without the width
  and selection checks.
- `nix/tests/regulatory`: `a2-width-20-mhz` and `a2-fixed-channel-selection` become `types-mesh5-width-20-mhz` and
  `types-fixed-channel-selection` (a type error, no check fails), with `types-mesh24-width-20-mhz` and the same three
  for `fcc`. A definitions table runs the profile type (`etsi`, `fcc`) and the reference node (`etsi`) over
  `allowedPairs` in one definition (evaluates) and split across definitions (fails evaluation).
- `profiles.json` and every shipped value are unchanged. 05 §4 (Structure, A2, A5) is updated; ADR-118 is marked.
- A second declaration of `skein.profiles`, which `readOnly` does not see, is refused by the seal (ADR-122, #360); one
  that splits `allowedPairs` also fails here, for the profile type alone too.
