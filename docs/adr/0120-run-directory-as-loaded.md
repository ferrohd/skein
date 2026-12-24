# ADR-120 The run's directory holds the scenario as it was loaded, and its route files

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-110 item 8 (what the run's directory holds) and ADR-103 item 4 (a route's file)
- **Issue / PR:** #312 (item 17), #340

## Decision
Owner decision after the Rust review of 2026-12-24.
1. **`scenario.toml` is the text the scenario was loaded from,** kept by the loaded scenario, not read from disk a
   second time.
2. **Each route file the scenario names is written at its path in the run's directory,** as it was read, so the
   directory loads again by itself and reproduces the run.
3. **A route's `file` is a path within the scenario's directory:** relative, without `..`, naming a file. Anything else
   is refused at the trajectory when the scenario is loaded.
4. **A route file may not take one of the run directory's own names** (`scenario.toml`, `run.toml`, `flows/`,
   `metrics/`, `events.csv`): the run refuses it before it creates anything. Every file is created new; nothing is
   written over (ADR-110 item 8).

## Why
- 08 §2.6 calls `scenario.toml` "the scenario as run". A copy made after loading could differ from it, and a route
  scenario's directory without its routes could not be run again.
- A route outside the scenario's directory would land outside the run's directory, or not be copied at all. Every
  example and VM test already names a route by a relative path within it.

## Rejected alternatives
- **Copying the files again from disk:** the same race, for the routes as well.
- **Leaving routes out:** the run's directory would not reproduce a route scenario.

## Consequences
- `Scenario::source` and `Scenario::routes`; `RunDir` writes them; `RouteFile`, the checked path.
- 08 §2.4 and §2.6; ADR-103 and ADR-110 are marked. The VM test `sim-links` compares the run's copies with the files.
