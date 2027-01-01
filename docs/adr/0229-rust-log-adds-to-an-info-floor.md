# ADR-229 `RUST_LOG`'s directives add to an INFO floor

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-218 item 2
- **Issue / PR:** #883, #1008

## Decision
Owner decision of 2027-01-01, in the review of #1008.
1. **INFO is a floor for every target.** A daemon's filter is tracing-subscriber's `EnvFilter` of the directives
   `info,` followed by `RUST_LOG`'s (`parse_lossy(format!("info,{directives}"))`, INFO as the default directive too).
   `RUST_LOG` is read once, at the start; a value that is not UTF-8 counts as none.
2. **`RUST_LOG`'s directives add to it:**
   - `skein_radiod=debug` raises radiod's own lines and keeps every other target at INFO;
   - `warn` alone replaces the floor;
   - `skein_radiod=off` silences that target only.
3. A directive the filter cannot read is skipped, with a line on stderr, as ADR-218 has it.

## Why
- ADR-218 item 2 read `RUST_LOG` as `EnvFilter` does on its own: its default directive applies only when no directive
  is given. So `RUST_LOG=skein_radiod=debug` turned every other target off, the libraries' warnings and errors
  included: a debugging drop-in that silences the rest is a trap on a node.
- With the floor, the one-target drop-in does what it reads as, and the stock forms still work: a global level
  (`warn`, `debug`) replaces the floor, and `off` for a target silences it.

## Rejected alternatives
- **`EnvFilter` as it comes (ADR-218 as written):** the surprise above. Writing `info,` before each drop-in's
  directives is a rule to remember on every bench.
- **A level of our own per daemon** (a `skein.settings` key, a `--log-level` flag): what ADR-218 rejected already.

## Consequences
- skein-runtime's `log::filter` (#1008), its tests (a target at `debug` keeps the rest at INFO, `=off` silences one
  target) and its `AGENTS.md`.
- skein-sim's subscriber (#891, which reads `RUST_LOG` under ADR-218) takes the same filter.
- 07 §6.2.
