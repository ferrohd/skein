# ADR-103 Mobility: every trajectory is a track; GeoJSON routes on the scenario's `geo_origin` **[Amended by ADR-120: item 4, a route's file within the scenario's directory]**

- **Status:** Accepted
- **Date:** 2026-12-21
- **Amends / supersedes:** ADR-091 (routes gain `height_m`, the scenario gains `geo_origin`, trajectory kinds by
  name); 08 §2.2, §2.4; 12 §5 (S2.06 split into S2.06a/S2.06b; S2.08 needs S2.06a)
- **Issue / PR:** #32 (S2.06a), #239 (S2.06b)

## Decision
Owner decisions while planning S2.06.
1. **S2.06 is split.** S2.06a covers tracks, routes, the local frame and `check --links --at`. S2.06b (#239) covers
   random waypoint and random placement.
2. **Every trajectory becomes a track** for the run.
   - **Shape:** waypoints at strictly increasing times, with straight-line movement at constant speed between two.
     Before the first waypoint a node is at the first; after the last, at the last.
   - **Position:** `Track::position_at(t)` computes a node's position from t alone, exactly. It does not depend on how
     often anything samples it: the link table, S2.08's update loop and the later fake GPS share the tracks.
   - **Time:** times are `Duration`s, to the nanosecond. A waypoint at the previous one's time moves that one to its
     place.
3. **Mininet-WiFi's models, not its code** (ADR-049).
   - **Ticks:** Mininet-WiFi moves nodes in wall-clock ticks (0.1 s when replaying positions, 0.5 s for its models)
     and rounds positions to centimetres.
   - **Random waypoint:** it gives a node a new destination only when exactly one node arrives in a tick
     (`len(arrived) == 1`).
   - **Routes are Skein's:** Mininet-WiFi reads no GeoJSON.
4. **Routes:** `trajectory = { kind = "route", file, speed_kmh, offset_s, height_m }`.
   - **File:** one GeoJSON LineString (RFC 7946), as a geometry, a Feature or a FeatureCollection of one Feature,
     with two or more positions and every longitude and latitude in range. A third number, an altitude above the
     ellipsoid, is ignored. georust's `geojson` crate reads it, and its types stay in `skein_sim::mobility`.
   - **Height:** `height_m` is required: the antenna's height above the ground all along, over flat ground (ADR-101).
   - **Motion:** the node waits at the first point until `offset_s`, drives the line at `speed_kmh`, and stops at the
     last point for the rest of the run.
   - **Loading:** the scenario reads its route files when it loads. A file that is not a route is a problem at its
     trajectory.
5. **`geo_origin = { lat_deg, lon_deg }`** puts the local frame's (0, 0) on the map (WGS84). It is required when the
   scenario has a route and optional otherwise; A1.03 (the fake GPS) decides whether every scenario needs one.
6. **The local frame is the plane tangent to the WGS84 ellipsoid at `geo_origin`**, as GeographicLib's
   `LocalCartesian` computes it: a place (height 0) goes to Earth-centred coordinates, then to east, north and up
   at the origin.
   - **Axes:** x is east and y is north.
   - **Up** is the Earth's curvature (8 m at 10 km). It is dropped, as the ground is flat.
   - **Error:** east and north fall short of the distance along the ground by about d³/6R²: under 1 cm within 10 km
     of the origin, about 4 m at 100 km.
7. **`skein-sim check --links --at SECONDS`** prints the links at that time of the run, with every node where its
   track puts it. A time after the run's end is an error.
8. **For S2.06b:** a random-waypoint node starts at its placement (`pos`, or its group's placement) and leaves for its
   first destination at t = 0. S2.06b decides its other parts.

## Why
- **Tracks:** a track is exact, independent of the sampling rate, and testable as data. It is how BonnMotion's movement
  files and ns-3's `WaypointMobilityModel` describe movement, and one type serves every model.
- **No ticks:** they would tie movement to S2.08's update rate (1–10 Hz) and to wall-clock jitter. Mininet-WiFi's
  random waypoint shows the cost: nodes that reach their destinations in the same tick get no new one. Without pauses
  they walk on past it, out of the area; with pauses they pause again.
- **`geo_origin` only with routes:** a scenario in metres needs no map. An implicit origin, such as the first point of
  the first route, would move the frame when routes are reordered.
- **Tangent plane:** an exact transformation, with an independent implementation to test against (GeographicLib's
  `CartConvert`, in nixpkgs). An equirectangular projection is off by tens of metres over 20 km at mid-latitudes;
  UTM has zones.
- **Stopping at the end:** a scenario chooses a route long enough for its run. Driving back and forth, or looping, can
  come with a scenario that needs it.
- **`geojson`:** it does the job (RFC 7946, with foreign members and bounding boxes), is maintained by georust, MIT or
  Apache-2.0, and adds only `log` and `tinyvec`.

## Rejected alternatives
- **Mininet-WiFi's tick loops:** see Why.
- **`geo_origin` in every scenario, or the first point of the first route:** see Why.
- **Equirectangular or UTM:** see Why.
- **Back and forth (Mininet-WiFi's `reverse`), or loops:** no scenario needs them yet.
- **Own serde types for GeoJSON:** code to own where a vetted crate does the job (ADR-081).
- **Random waypoint from its steady state** (Navidi & Camp 2004, Mininet-WiFi's default): it ignores placements.

## Consequences
- **Code:** `skein_sim::mobility` (`Track`, `GeoLine`, `RoutePath`, `LocalFrame`); `RunNode::track`;
  `LinkTable::at(run, image, t)`, which places every node; `check --links --at`.
- **Tests:**
  - hand calculations: a route with a corner, a thousandth of a degree at the equator;
  - GeographicLib's vectors from `tools/local-frame-reference`, kept equal by `checks.rust-fixtures`;
  - GeoJSON forms, accepted and refused;
  - properties: never faster than the route's speed, waiting at the start and stopping at the end;
  - `check --links --at` on `gateway-failover`.
- **Scenarios:** `gateway-failover` gets `geo_origin` and its route's `height_m`.
- **Docs:** 08 §2.2, §2.4; 07 §6.3; 12 (S2.06a/S2.06b, S2.08); ADR-091.
