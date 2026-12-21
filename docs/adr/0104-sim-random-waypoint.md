# ADR-104 Random waypoint and random placement: Mininet-WiFi's model as tracks, draws per node ID, a 1-m area floor, a trip limit

- **Status:** Accepted
- **Date:** 2026-12-21
- **Amends / supersedes:** ADR-091 (`[[nodes]]` gain `random_waypoint` trajectories, `[[groups]]` gain `mobility` and
  `random` placement); adds two purposes to ADR-101's `sim-rng-v1`; 08 §2.2, §2.4
- **Issue / PR:** #239 (S2.06b)

## Decision
Owner decisions while planning S2.06b, after ADR-103 item 8.
1. **Random waypoint** (Johnson & Maltz 1996, as Mininet-WiFi has it), on a track (ADR-103).
   - **A trip:** a straight line to a destination uniform in the area, at a speed uniform in `speed_kmh`, then a
     pause uniform in `pause_s`. Trips repeat until the run ends.
   - **Start:** the node's placement, leaving at t = 0 (ADR-103 item 8).
   - **Height:** constant, the node's `height_m`. Mininet-WiFi's random waypoint is 2-D.
   - **`[[nodes]]`:** `trajectory = { kind = "random_waypoint", pos, height_m, area, speed_kmh, pause_s }`.
   - **`[[groups]]`:** `mobility = { kind = "random_waypoint", area, speed_kmh, pause_s }`, from each member's
     placement.
   - **Values:**
     - `area = { min = [x, y], max = [x, y] }`, each side at least 1 m;
     - `speed_kmh` and `pause_s` are `[low, high]`, with low ≤ high, speeds above 0 and pauses 0 or more; a fixed value
       is `[v, v]`;
     - no defaults.
2. **Random placement:** `placement = { kind = "random", area, height_m }` puts each member uniformly in the area,
   independently of the others, as BonnMotion and ns-3's `RandomRectanglePositionAllocator` do.
3. **`sim-rng-v1` gets two purposes,** `Placement(node)` and `Mobility(node)`, each keyed by the node's ID (parts = the
   ID's byte):
   - **`placement`:** east, then north;
   - **`mobility`:** for each trip east, north, speed and pause, always all four, so the sequence never shifts.

   A node's place and walk depend only on the seed and its ID, not on the run's size or on other nodes.
4. **Arithmetic `tools/mobility-reference` repeats operation by operation:**
   - **Interpolation:** lerp(a, b, u) = a(1 − u) + b·u, clamped to [a, b].
   - **Distance:** √(dx² + dy²), not `hypot`, whose last bit differs between libraries.
   - **Times:** rounded to the nanosecond, ties to even, as Rust's `Duration` does from an `f64`.
5. **A node's walk makes at most 100 000 trips** before the run ends (`MAX_TRIPS`, 8 MB of waypoints).
   - **When it is checked:** a scenario's default run cannot fail, so loading checks every walk it has. A
     `[[nodes]]` walk is the same in every run and is checked with its trajectory. A group's walks are checked in the
     default run, at the group. A run of another size whose group walk needs more fails with
     `SizeError::TooManyTrips`, naming the node, as a size that does not fit fails.
   - **A resource limit, not a model value:** realistic walks are far below it. Walking at 5 km/h in 1 km² for
     600 s takes about 3 trips; a vehicle at 100 km/h in 1 km² for 24 h, about 4 500.
6. **Group movement** (Reference Point Group Mobility) is not part of S2.06b. #241 sets out the options.

## Why
- **The model:** random waypoint is the MANET baseline, with the distributions of Mininet-WiFi, BonnMotion and ns-3.
  08 §2.5's `grid-walk` needs it.
- **Its known behaviour is documented, not corrected:**
  - **Speed decay** (Yoon, Liu & Noble 2003): with a minimum speed of 0 the average speed decays to 0, so speeds are
    above 0. Even so, the time-averaged speed is (max − min) / ln(max / min), below the interval's middle, because slow
    trips last longer: 4.33 km/h for 3–6 km/h.
  - **Density** (Bettstetter, Resta & Santi 2003): nodes spend more time near the middle of the area than near its
    edges.
  - **Start-up phase:** nodes leave their placements at t = 0, so the first trips are not yet in the model's long-run
    distribution.
- **Keys by node ID:** the link's shadowing (ADR-101) uses node IDs too, so there is one key layout to define and test.
- **1-m floor:** an area that is a point, with zero pauses, never lets time advance. 1 m is the link budget's reference
  distance (ADR-101): moves within it change no link.
- **Trip limit:** the plan caps no speed for walkers or drones, so absurd speeds could make millions of trips. The
  limit bounds memory and time without a model value.
- **Uniform placement:** the baseline. A minimum spacing needs a rule for an area that cannot hold every node, and the
  link budget counts antennas nearer than 1 m as 1 m apart.

## Rejected alternatives
- **Keys by group and member:** a member keeps its walk when other groups grow, at the cost of two key layouts.
- **A diagonal of at least 1 m, allowing lines, or no floor:** routes cover roads, and with no floor a run can hang.
- **Minimum spacing for random placement:** see Why.
- **A random height per trip** (BonnMotion's 3-D random waypoint): no scenario needs it yet.
- **A speed cap:** a model value the plan does not give (08 has ≤ 100 km/h only for convoys, A-REG-1).
- **Mininet-WiFi's tick loop and its steady-state start:** ADR-103.

## Consequences
- **Code:**
  - `skein_sim::mobility::walk` and `MAX_TRIPS`;
  - `Trajectory::RandomWaypoint`, `Mobility`, `Placement::Random`, `Area` and `Interval`;
  - `Trajectory::track(node, seed, until)`; `ProblemKind::TooManyTrips` at load, `SizeError::TooManyTrips` for
    another size;
  - `sim-rng-v1`'s purposes `placement` and `mobility`;
  - points print to the centimetre.
- **Tests:**
  - the vectors of `tools/mobility-reference`, kept equal by `checks.rust-fixtures`, with times exact to the
    nanosecond;
  - properties: nodes keep to their area, speeds and pauses, and walk until the run ends;
  - statistics: destinations are uniform, and the time-averaged speed is Yoon et al.'s;
  - a node's walk is the same at every size of a run;
  - the trip limit, at load for a `[[nodes]]` walk and a group's default run, and for a larger run;
  - `check` on `walk`.
- **Scenarios:** `walk` (`crates/skein-sim/tests/scenarios`), a small grid-walk.
- **Docs:** 08 §2.2, §2.4; 07 §6.3; ADR-091.
